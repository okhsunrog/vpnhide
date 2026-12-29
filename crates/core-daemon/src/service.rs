//! `vpnhide-core service`: the module's whole boot entry. The root manager's
//! `service.sh` is a single `exec` of this; every path, flag and lifecycle step the
//! script used to set up (persist dir, phase markers, production env, backgrounding,
//! log redirection) lives here, from compiled-in constants plus the binary's own
//! location (`MODDIR`).

use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

mod live_update;

pub fn record_manager_install(path: &Path) {
    if let Err(error) = live_update::record(path) {
        eprintln!("Core live activation unavailable: {error}");
    }
}

/// Core's private state dir (journal, markers, boot status, log).
pub const PERSIST_DIR: &str = "/data/adb/vpnhide/core";
/// The root managers' module root (Magisk, KernelSU, APatch).
pub const MODULES_ROOT: &str = "/data/adb/modules";
/// The app's device-encrypted data dir; core binds its socket inside it.
pub const APP_DATA_DIR: &str = "/data/user_de/0/dev.okhsunrog.vpnhide";
pub const CONFIG_PATH: &str = "/data/system/vpnhide_config.json";
pub const KMOD_CTL: &str = "/proc/vpnhide_ctl";
pub const KPM_LOCK: &str = "/data/adb/vpnhide_kpm/ctl.lock";

/// The modules root this binary was installed under (`MODDIR/..`), falling back to the
/// compiled-in root when the binary is not inside a `modules` dir (e.g. a manual run).
pub fn modules_root(exe: &Path) -> PathBuf {
    exe.parent()
        .and_then(Path::parent)
        .filter(|root| root.file_name().is_some_and(|n| n == "modules"))
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(MODULES_ROOT))
}

/// The production configuration, as the variables the daemon's lanes read. Enabled only
/// by this entry point; plain runs disable native/Ports/effect writers by default, but still write config/journal.
pub fn production_env(modules: &Path) -> Vec<(&'static str, String)> {
    let persist = Path::new(PERSIST_DIR);
    let p = |rel: &str| persist.join(rel).display().to_string();
    vec![
        ("VPNHIDE_CONFIG_PATH", CONFIG_PATH.into()),
        ("VPNHIDE_JOURNAL_PATH", p("operations.json")),
        ("VPNHIDE_CORE_OWNER_DIR", PERSIST_DIR.into()),
        ("VPNHIDE_CORE_ADOPT", "1".into()),
        ("VPNHIDE_BOOT_APPLY", "1".into()),
        ("VPNHIDE_KMOD_CTL", KMOD_CTL.into()),
        // Native backends: core is their only loader and writer (backend modules ship
        // artifacts only).
        ("VPNHIDE_KERNEL_MODULES", modules.display().to_string()),
        ("VPNHIDE_KPM_LOCK", KPM_LOCK.into()),
        (
            "VPNHIDE_ZYGISK_MODULE",
            modules.join("vpnhide_zygisk").display().to_string(),
        ),
        ("VPNHIDE_PORTS", "1".into()),
        ("VPNHIDE_PORTS_OWNER_MARKER", p("ports_owned")),
        // App IPC: socket in the app's own data dir, peer-checked (SO_PEERCRED).
        ("VPNHIDE_APP_DATA_DIR", APP_DATA_DIR.into()),
        // Typed root work the app may ask for (diagnostics probes, fixed effects).
        ("VPNHIDE_ROOT_EFFECTS", "1".into()),
    ]
}

/// Only project-owned runtime knobs are replaced. Root-manager variables and
/// PATH are deliberately retained; this is not a general process sandbox.
fn environment_overrides(
    keys: impl IntoIterator<Item = std::ffi::OsString>,
    modules: &Path,
) -> Vec<(std::ffi::OsString, Option<std::ffi::OsString>)> {
    use std::os::unix::ffi::OsStrExt;
    keys.into_iter()
        .filter(|key| key.as_bytes().starts_with(b"VPNHIDE_"))
        .map(|key| (key, None))
        .chain(
            production_env(modules)
                .into_iter()
                .map(|(key, value)| (key.into(), Some(value.into()))),
        )
        .collect()
}

/// # Safety
/// Call only from the single-threaded entry point, before starting Tokio/threads.
pub unsafe fn configure_production_environment(modules: &Path) {
    let overrides = environment_overrides(std::env::vars_os().map(|(key, _)| key), modules);
    for (key, value) in overrides {
        // SAFETY: guaranteed by this function's caller before any thread exists.
        unsafe {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// Prepare the persist dir and phase markers, export the production profile into this
/// process, then detach from the manager's script runner with stdout/stderr appended to
/// `core.log`. Returns in the detached child only; the parent exits 0 so the manager's
/// late-start step completes at once.
///
/// Must run before any thread exists (the environment is written and the process forks).
pub fn enter() {
    let persist = Path::new(PERSIST_DIR);
    // Magisk may start service scripts with umask 000. Create both private
    // directories as 0700 instead of relying on the caller's umask.
    let _ = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(persist);
    let _ = fs::set_permissions(persist, fs::Permissions::from_mode(0o700));
    let _ = fs::write(persist.join("boot_phase"), "phase=service\n");
    // Diagnostics-only adoption marker (core is the sole writer by construction).
    let owned = persist.join("config_owned");
    if !owned.exists() {
        let _ = fs::write(&owned, "owned-by-core\n");
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(MODULES_ROOT));
    // Prepare the supervisor's descendants deterministically; worker also
    // establishes this preset when invoked directly, before starting Tokio.
    unsafe { configure_production_environment(&modules_root(&exe)) };
    detach(&persist.join("core.log"));
    let started = now_utc();
    eprintln!("phase=starting {started}");
}

fn detach(log: &Path) {
    // SAFETY: single-threaded here (see `enter`); fork duplicates only this thread.
    match unsafe { libc::fork() } {
        -1 => {
            eprintln!("core: fork failed: {}", std::io::Error::last_os_error());
            return;
        }
        0 => {}
        _ => std::process::exit(0),
    }
    // SAFETY: setsid in the fresh child: leave the manager's session/process group.
    unsafe { libc::setsid() };
    let null = CString::new("/dev/null").expect("static path");
    // SAFETY: plain open/dup2 on fds this process owns.
    unsafe {
        let fd = libc::open(null.as_ptr(), libc::O_RDONLY);
        if fd >= 0 {
            libc::dup2(fd, 0);
            libc::close(fd);
        }
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(log) {
        let _ = fs::set_permissions(log, fs::Permissions::from_mode(0o600));
        // SAFETY: dup2 onto stdout/stderr from a valid open fd.
        unsafe {
            libc::dup2(file.as_raw_fd(), 1);
            libc::dup2(file.as_raw_fd(), 2);
        }
    }
}

/// Append the exit marker the old script wrote after the daemon returned.
pub fn exited(code: i32) {
    eprintln!("phase=exited rc={code} {}", now_utc());
    let _ = std::io::stderr().flush();
}

/// A small boot supervisor. Only the worker owns config/journal locks; the
/// supervisor has its own lifetime lock so repeated service entries do not
/// create competing restart loops. Intentional clean exit and ownership refusal
/// stop supervision; crashes restart with bounded backoff.
pub fn supervise() -> i32 {
    let persist = Path::new(PERSIST_DIR);
    let _guard = match crate::instance::InstanceGuard::acquire([persist.join("supervisor.lock")]) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("core: service supervisor already present: {error}");
            return 73;
        }
    };
    let exe = match File::open("/proc/self/exe") {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("core: cannot locate worker: {error}");
            return 1;
        }
    };
    let paths = live_update::paths();
    supervise_worker(
        &paths.active(),
        persist,
        Duration::from_secs(1),
        Some(&paths),
        || worker_command(&exe),
    )
}

fn worker_command(exe: &File) -> Command {
    let mut command = Command::new(format!("/proc/self/fd/{}", exe.as_raw_fd()));
    command.arg("service-worker");
    command
}

fn terminate(child: &Child) {
    // The supervisor retains the unreaped child, so the PID cannot be reused.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
}

fn supervise_worker(
    module: &Path,
    persist: &Path,
    initial_backoff: Duration,
    update_paths: Option<&crate::maintenance::replacement::ReplacementPaths>,
    mut command: impl FnMut() -> Command,
) -> i32 {
    let mut backoff = initial_backoff;
    let mut handled = Vec::new();
    let mut staged: Option<live_update::Candidate> = None;
    let mut pending: Option<Vec<u8>> = None;
    loop {
        if !module.is_dir() || module.join("disable").exists() || module.join("remove").exists() {
            let _ = fs::write(
                persist.join("supervisor_status"),
                "stopped=module_disabled_or_removed\n",
            );
            return 0;
        }
        if let Some(receipt) = pending.take() {
            staged = update_paths.and_then(|paths| {
                live_update::Candidate::open(paths, &receipt).unwrap_or_else(|error| {
                    eprintln!("Core live activation cancelled after shutdown: {error}");
                    None
                })
            });
        }
        if let (Some(candidate), Some(paths)) = (&staged, update_paths)
            && candidate.image.require_unchanged(&paths.staged()).is_err()
        {
            staged = None;
        }
        let started = Instant::now();
        let mut command = staged
            .as_ref()
            .map_or_else(&mut command, |c| worker_command(&c.file));
        let parent = unsafe { libc::getpid() };
        // SAFETY: only async-signal-safe syscalls in the fork child. The worker
        // terminates with its supervisor, including the fork/prctl race window.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
        let mut stage_ready = staged.is_none();
        let result = command.spawn().and_then(|mut child| {
            let _ = fs::write(
                persist.join("supervisor_status"),
                format!("running=1 pid={}\n", child.id()),
            );
            let Some(paths) = update_paths else {
                return child.wait();
            };
            if !stage_ready {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        terminate(&child);
                        child.wait()?;
                        return Err(error);
                    }
                };
                while started.elapsed() < Duration::from_secs(35) {
                    if let Some(status) = child.try_wait()? {
                        return Ok(status);
                    }
                    if live_update::ready(&runtime, paths) {
                        stage_ready = true;
                        eprintln!("core: verified staged worker ready pid={}", child.id());
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                if !stage_ready {
                    terminate(&child);
                    return child.wait();
                }
            }
            loop {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
                if let Ok(receipt) = live_update::receipt(paths)
                    && receipt != handled
                    && let Ok(Some(candidate)) = live_update::Candidate::open(paths, &receipt)
                {
                    handled = receipt;
                    let running = File::open(format!("/proc/{}/exe", child.id()));
                    if !running.is_ok_and(|file| candidate.image.require_running(&file).is_ok()) {
                        eprintln!("core: switching to the verified KernelSU staged worker");
                        pending = Some(handled.clone());
                        terminate(&child);
                        return child.wait();
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        if pending.is_some() {
            backoff = initial_backoff;
            continue;
        }
        if !stage_ready {
            eprintln!(
                "core: staged worker failed readiness ({result:?}); restoring original worker"
            );
            staged = None;
            continue;
        }
        if result
            .as_ref()
            .is_ok_and(|status| status.success() || status.code() == Some(73))
        {
            let code = result.ok().and_then(|status| status.code()).unwrap_or(0);
            let _ = fs::write(
                persist.join("supervisor_status"),
                format!("stopped=worker_exit rc={code}\n"),
            );
            return code;
        }
        if started.elapsed() >= Duration::from_secs(60) {
            backoff = initial_backoff;
        }
        eprintln!(
            "core: worker exited {result:?}; restart in {}s",
            backoff.as_secs()
        );
        let _ = fs::write(
            persist.join("supervisor_status"),
            format!("restarting=1 delay_s={}\n", backoff.as_secs()),
        );
        std::thread::sleep(backoff);
        backoff = (backoff * 2).min(Duration::from_secs(60));
    }
}

fn now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix={secs}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_child_fixture() {
        let Some(path) = std::env::var_os("VPNHIDE_SUPERVISOR_FIXTURE") else {
            return;
        };
        let path = PathBuf::from(path);
        match std::env::var("VPNHIDE_SUPERVISOR_FIXTURE_MODE")
            .unwrap()
            .as_str()
        {
            "owner_refusal" => std::process::exit(73),
            "crash_once" => {
                if !path.exists() {
                    fs::write(path, b"first-worker-crashed").unwrap();
                    std::process::exit(9);
                }
            }
            _ => panic!("unknown fixture mode"),
        }
    }

    fn fixture_command(path: &Path, mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "service::tests::supervisor_child_fixture",
                "--nocapture",
            ])
            .env("VPNHIDE_SUPERVISOR_FIXTURE", path)
            .env("VPNHIDE_SUPERVISOR_FIXTURE_MODE", mode)
            .stdout(std::process::Stdio::null());
        command
    }

    #[test]
    fn supervisor_restarts_a_crash_but_stops_on_clean_exit_or_ownership_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("crash-marker");
        let mut starts = 0;
        let code = supervise_worker(
            dir.path(),
            dir.path(),
            Duration::from_millis(1),
            None,
            || {
                starts += 1;
                fixture_command(&marker, "crash_once")
            },
        );
        assert_eq!(code, 0);
        assert_eq!(starts, 2);
        assert!(marker.exists());
        starts = 0;
        let code = supervise_worker(
            dir.path(),
            dir.path(),
            Duration::from_millis(1),
            None,
            || {
                starts += 1;
                fixture_command(&marker, "owner_refusal")
            },
        );
        assert_eq!(code, 73);
        assert_eq!(starts, 1);
        assert!(
            fs::read_to_string(dir.path().join("supervisor_status"))
                .unwrap()
                .contains("rc=73")
        );
    }

    #[test]
    fn supervisor_does_not_launch_disabled_modules() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("disable"), "").unwrap();
        assert_eq!(
            supervise_worker(
                dir.path(),
                dir.path(),
                Duration::from_millis(1),
                None,
                || panic!("disabled module launched")
            ),
            0
        );
    }

    #[test]
    fn modules_root_comes_from_moddir_or_the_compiled_in_root() {
        assert_eq!(
            modules_root(Path::new("/data/adb/modules/vpnhide_core/vpnhide-core")),
            PathBuf::from("/data/adb/modules")
        );
        assert_eq!(
            modules_root(Path::new("/tmp/x/vpnhide-core")),
            PathBuf::from(MODULES_ROOT)
        );
    }

    #[test]
    fn production_env_enables_every_writer_with_fixed_paths() {
        let env = production_env(Path::new("/data/adb/modules"));
        let get = |k: &str| {
            env.iter()
                .find(|(key, _)| *key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("VPNHIDE_BOOT_APPLY"), Some("1"));
        assert_eq!(get("VPNHIDE_CORE_ADOPT"), Some("1"));
        assert_eq!(get("VPNHIDE_ROOT_EFFECTS"), Some("1"));
        assert_eq!(get("VPNHIDE_KERNEL_MODULES"), Some("/data/adb/modules"));
        assert_eq!(get("VPNHIDE_KPM_LOCK"), Some(KPM_LOCK));
        assert_eq!(
            get("VPNHIDE_ZYGISK_MODULE"),
            Some("/data/adb/modules/vpnhide_zygisk")
        );
        assert_eq!(get("VPNHIDE_APP_DATA_DIR"), Some(APP_DATA_DIR));
        assert_eq!(
            get("VPNHIDE_PORTS_OWNER_MARKER"),
            Some("/data/adb/vpnhide/core/ports_owned")
        );
        assert!(env.iter().all(|(k, _)| *k != "VPNHIDE_CORE_ALLOW_UIDS"));
    }
}

#[cfg(test)]
mod environment_tests {
    use super::*;
    #[test]
    fn production_replaces_owned_overrides_but_preserves_manager_environment() {
        use std::{collections::BTreeMap, ffi::OsString};
        let mut env: BTreeMap<OsString, OsString> = [
            ("PATH", "/manager/bin:/system/bin"),
            ("KSU", "true"),
            ("VPNHIDE_CONFIG_PATH", "/tmp/foreign.json"),
            ("VPNHIDE_APP_DATA_DIR", "/tmp/foreign-app"),
            ("VPNHIDE_CORE_ALLOW_UIDS", "garbage"),
            ("VPNHIDE_TEST_CRASH_AFTER", "persist"),
            ("VPNHIDE_TEST_DELAY_MS", "999999"),
            ("VPNHIDE_PORTS_PM_DUMP", "/tmp/foreign-pm"),
            ("VPNHIDE_OBSERVE_UID", "99999"),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
        for (key, value) in environment_overrides(
            env.keys().cloned().collect::<Vec<_>>(),
            Path::new("/data/adb/modules"),
        ) {
            match value {
                Some(value) => {
                    env.insert(key, value);
                }
                None => {
                    env.remove(&key);
                }
            }
        }
        assert_eq!(
            env.get(std::ffi::OsStr::new("PATH")).unwrap(),
            "/manager/bin:/system/bin"
        );
        assert_eq!(env.get(std::ffi::OsStr::new("KSU")).unwrap(), "true");
        assert_eq!(
            env.get(std::ffi::OsStr::new("VPNHIDE_CONFIG_PATH"))
                .unwrap(),
            CONFIG_PATH
        );
        assert_eq!(
            env.get(std::ffi::OsStr::new("VPNHIDE_APP_DATA_DIR"))
                .unwrap(),
            APP_DATA_DIR
        );
        for key in [
            "VPNHIDE_CORE_ALLOW_UIDS",
            "VPNHIDE_TEST_CRASH_AFTER",
            "VPNHIDE_TEST_DELAY_MS",
            "VPNHIDE_PORTS_PM_DUMP",
            "VPNHIDE_OBSERVE_UID",
        ] {
            assert!(!env.contains_key(std::ffi::OsStr::new(key)));
        }
    }
}
