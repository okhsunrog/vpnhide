use super::*;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    sync::OnceLock,
};
fn binary() -> &'static Path {
    static BINARY: OnceLock<(File, PathBuf)> = OnceLock::new();
    &BINARY
        .get_or_init(|| {
            let root = tempfile::tempdir().unwrap();
            let output = root.path().join("fixture-manager");
            let status = Command::new("rustc")
                .arg("--edition=2024")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/maintenance-manager.rs"
                ))
                .arg("-o")
                .arg(&output)
                .status()
                .unwrap();
            assert!(status.success());
            // Keep an FD lease, not a leaked temporary directory. Rust statics do
            // not run destructors at process exit; the kernel still closes this FD.
            let binary = File::open(&output).unwrap();
            let path = PathBuf::from(format!("/proc/self/fd/{}", binary.as_raw_fd()));
            (binary, path)
        })
        .1
}

fn install_executable(path: &Path) {
    // A parallel test can fork while we are writing the ELF. Even an
    // O_CLOEXEC writer inherited by that child blocks exec until it exits
    // or execs. Only the fixture child opens the new inode for writing.
    let dir = tempfile::tempdir_in(path.parent().unwrap()).unwrap();
    let staged = dir.path().join("manager");
    let status = Command::new(binary())
        .arg("--copy-fixture")
        .arg(&staged)
        .status()
        .unwrap();
    assert!(status.success());
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(staged, path).unwrap();
}

pub(crate) fn install(root: &Path) -> Manager {
    let private = root.join(crate::service::PERSIST_DIR.trim_start_matches('/'));
    fs::create_dir_all(&private).unwrap();
    fs::set_permissions(private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(root.join("data/adb/modules/vpnhide_core")).unwrap();
    fs::write(
        root.join("data/adb/modules/vpnhide_core/module.prop"),
        "id=vpnhide_core\n",
    )
    .unwrap();
    let path = root.join("data/adb/ksud");
    install_executable(&path);
    Manager::discover_owned(root, unsafe { libc::geteuid() }).unwrap()
}
pub(crate) fn discover(root: &Path) -> Manager {
    Manager::discover_owned(root, unsafe { libc::geteuid() }).unwrap()
}

#[test]
fn real_manager_reads_retained_package_fd_and_exit_zero_is_only_dispatch_evidence() {
    let root = tempfile::tempdir().unwrap();
    let manager = install(root.path());
    fs::write(root.path().join("data/adb/mode"), "none").unwrap();
    let package = root.path().join("private.zip");
    fs::write(&package, b"exact authenticated private bytes").unwrap();
    let file = File::open(&package).unwrap();
    fs::remove_file(&package).unwrap();
    let result = manager.stage(&file).unwrap();
    assert!(result.output.status.success());
    assert!(!result.timed_out);
    assert_eq!(
        fs::read(root.path().join("data/adb/observed-package")).unwrap(),
        b"exact authenticated private bytes"
    );
    assert!(
        !root
            .path()
            .join("data/adb/modules_update/vpnhide_core")
            .exists()
    );
    assert_eq!(
        fs::read_to_string(root.path().join("data/adb/dispatch-count")).unwrap(),
        "1"
    );
}
#[test]
fn named_installer_copy_is_temporary_and_replacement_fails_closed() {
    let root = tempfile::tempdir().unwrap();
    let manager = install(root.path());
    let input = tempfile::tempfile_in(root.path()).unwrap();
    use std::os::unix::fs::FileExt;
    input.write_all_at(b"byte-exact zip", 0).unwrap();
    let sealed = crate::payloads::frozen::FrozenPayload::copy(&input).unwrap();
    let dir = root.path().join("data/adb");
    fs::write(dir.join("mode"), "swap-input").unwrap();
    assert!(manager.stage(sealed.file()).is_err());
    assert_eq!(
        fs::read(dir.join("observed-package")).unwrap(),
        b"byte-exact zip"
    );
    assert_eq!(fs::read_to_string(dir.join("dispatch-count")).unwrap(), "1");
    let mut bytes = [0; 14];
    sealed.file().read_exact_at(&mut bytes, 0).unwrap();
    assert_eq!(&bytes, b"byte-exact zip");
    let private = root
        .path()
        .join(crate::service::PERSIST_DIR.trim_start_matches('/'));
    assert_eq!(fs::read_dir(&private).unwrap().count(), 0);
    fs::set_permissions(&private, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(manager.stage(sealed.file()).is_err());
    assert_eq!(fs::read_to_string(dir.join("dispatch-count")).unwrap(), "1");
}
#[test]
fn magisk_usage_status_and_duplicate_runtime_image_match_the_device() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data/adb/magisk");
    fs::create_dir_all(&dir).unwrap();
    let installed = dir.join("magisk");
    install_executable(&installed);
    let owner = unsafe { libc::geteuid() };
    let find = || Manager::discover_owned(root.path(), owner);
    assert_eq!(find().unwrap().identity.kind, ManagerKind::Magisk);
    fs::write(dir.join("bad-help"), b"").unwrap();
    assert!(find().is_err());
    fs::remove_file(dir.join("bad-help")).unwrap();

    let runtime = root.path().join("debug_ramdisk/magisk");
    fs::create_dir(runtime.parent().unwrap()).unwrap();
    install_executable(&runtime);
    assert_ne!(
        runtime.metadata().unwrap().ino(),
        installed.metadata().unwrap().ino()
    );
    assert_eq!(find().unwrap().identity.kind, ManagerKind::Magisk);
    // Both paths report the same version even after the bytes diverge.
    use std::io::Write;
    OpenOptions::new()
        .append(true)
        .open(runtime)
        .unwrap()
        .write_all(b"another build")
        .unwrap();
    assert!(find().is_err());
}

#[test]
fn swapped_executable_and_new_custom_installer_invalidate_preparation() {
    let root = tempfile::tempdir().unwrap();
    let manager = install(root.path());
    manager.require_unchanged().unwrap();
    let meta = root.path().join("data/adb/modules/custom");
    fs::create_dir(&meta).unwrap();
    fs::write(meta.join("module.prop"), "id=custom\nmetamodule=true\n").unwrap();
    fs::write(meta.join("metainstall.sh"), "untrusted custom installer").unwrap();
    assert!(manager.require_unchanged().is_err());
    fs::remove_dir_all(meta).unwrap();
    manager.require_unchanged().unwrap();
    let path = root.path().join("data/adb/ksud");
    fs::remove_file(&path).unwrap();
    install_executable(&path);
    assert!(manager.require_unchanged().is_err());
}
#[test]
fn ambiguous_manager_and_symlink_escape_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let _ = install(root.path());
    install_executable(&root.path().join("data/adb/apd"));
    assert!(Manager::discover_owned(root.path(), unsafe { libc::geteuid() }).is_err());
    fs::remove_file(root.path().join("data/adb/apd")).unwrap();
    symlink(binary(), root.path().join("data/adb/apd")).unwrap();
    assert!(Manager::discover_owned(root.path(), unsafe { libc::geteuid() }).is_err());
}
#[test]
fn properties_do_not_guess_escaped_or_duplicate_installer_semantics() {
    for raw in [
        "metamodule:true",
        "metamodule true",
        "metamodule=tr\\ue",
        "metamodule=true\nmetamodule=false",
    ] {
        assert!(simple_properties(raw).is_err(), "{raw}");
    }
    assert_eq!(
        simple_properties("# comment\nmetamodule = true\n").unwrap()["metamodule"],
        "true"
    );
}

#[test]
fn platform_data_parent_is_distinct_from_privileged_adb_boundary() {
    let root = tempfile::tempdir().unwrap();
    let manager = install(root.path());
    // Model AOSP /data: system:system 0771. As root (CI containers) that is
    // uid/gid 1000; an unprivileged owner keeps its own uid and primary gid.
    if unsafe { libc::geteuid() } == 0 {
        std::os::unix::fs::chown(root.path().join("data"), Some(1000), Some(1000)).unwrap();
    }
    fs::set_permissions(root.path().join("data"), fs::Permissions::from_mode(0o771)).unwrap();
    manager.require_unchanged().unwrap();
    fs::set_permissions(
        root.path().join("data/adb"),
        fs::Permissions::from_mode(0o771),
    )
    .unwrap();
    assert!(manager.require_unchanged().is_err());
}

#[test]
fn replacing_discovery_symlink_cannot_reuse_the_old_pinned_target() {
    let root = tempfile::tempdir().unwrap();
    let _ = install(root.path());
    let original = root.path().join("data/adb/ksud");
    let target = root.path().join("data/adb/manager-real");
    fs::rename(&original, &target).unwrap();
    symlink("manager-real", &original).unwrap();
    let manager = Manager::discover_owned(root.path(), unsafe { libc::geteuid() }).unwrap();
    install_executable(&root.path().join("data/adb/manager-new"));
    fs::remove_file(&original).unwrap();
    symlink("manager-new", &original).unwrap();
    assert!(manager.require_unchanged().is_err());
}
