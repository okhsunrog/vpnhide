use super::*;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

fn fixture(root: &Path) -> Arc<CoreState> {
    let module = root.join("data/adb/modules/vpnhide_core");
    let core = root.join("data/adb/vpnhide/core");
    let config = root.join("data/system/vpnhide_config.json");
    for directory in [&module, &core, config.parent().unwrap()] {
        fs::create_dir_all(directory).unwrap();
    }
    fs::set_permissions(module.parent().unwrap(), fs::Permissions::from_mode(0o777)).unwrap();
    fs::write(
        module.join("module.prop"),
        "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
    )
    .unwrap();
    fs::write(module.join("vpnhide-core"), b"worker").unwrap();
    fs::write(core.join("core.log"), "log").unwrap();
    fs::write(root.join("data/adb/vpnhide/superkey"), "test").unwrap();
    fs::write(root.join("data/system/vpnhide_lsposed_state"), "enabled").unwrap();
    fs::create_dir_all(root.join("data/adb/modules/provider")).unwrap();
    let mut policy = CanonicalConfig::default();
    policy.apps.insert(
        "test.app".into(),
        vpnhide_core_rpc::AppConfig {
            java: true,
            ..Default::default()
        },
    );
    config_file::write_atomic(&config, &policy).unwrap();
    let state = CoreState::load_with_journal(
        Publisher::new(73, Default::default()),
        config,
        Some(core.join("operations.json")),
        None,
    )
    .unwrap();
    state.set_effect_paths(Some(crate::effects::EffectPaths {
        root: root.to_owned(),
    }));
    state
}

fn worker(root: &Path) -> File {
    File::open(root.join("data/adb/modules/vpnhide_core/vpnhide-core")).unwrap()
}
fn remove(state: &CoreState, worker: File) -> Outcome {
    let base = BaseRef {
        revision: state.config_revision(),
    };
    state
        .call_writer(move |s| s.remove_on_writer(73, base, &worker, unsafe { libc::geteuid() }))
        .unwrap()
}

#[test]
fn removal_erases_data_marks_only_core_and_stops_queued_writes() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    // Hold the writer until both removal and a later write are in its queue.
    // The latter would recreate operations.json if it were allowed to run.
    let (resume, pending) = std::sync::mpsc::channel();
    let (removed, result) = std::sync::mpsc::channel();
    let (next, queued) = std::sync::mpsc::channel();
    let current = worker(root);
    let base = BaseRef {
        revision: state.config_revision(),
    };
    state
        .engine
        .enqueue_test(Box::new(move |s| {
            pending.recv().unwrap();
            removed
                .send(s.remove_on_writer(73, base, &current, unsafe { libc::geteuid() }))
                .unwrap();
        }))
        .unwrap();
    state
        .engine
        .enqueue_test(Box::new(move |s| {
            let _ = next.send(s.issue_operation_id_direct());
        }))
        .unwrap();
    resume.send(()).unwrap();
    assert_eq!(result.recv().unwrap(), Outcome::PendingReboot);
    assert!(queued.recv().is_err());
    assert!(root.join("data/adb/modules/vpnhide_core/remove").is_file());
    assert!(!root.join("data/adb/modules/provider/remove").exists());
    assert!(root.join("data/adb/modules/provider").is_dir());
    assert!(
        root.join("data/adb/modules/vpnhide_core/vpnhide-core")
            .is_file()
    );
    assert!(!state.has_config());
    assert!(state.issue_operation_id().is_err());
    state.shutdown();
    for path in [
        "data/adb/vpnhide",
        "data/system/vpnhide_config.json",
        "data/system/vpnhide_lsposed_state",
    ] {
        assert!(!root.join(path).exists(), "{path}");
    }
}

#[test]
fn ordinary_reset_never_schedules_removal_or_wipes_the_journal() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    let op = state.issue_operation_id().unwrap();
    state.submit_command(op, CoreCommand::FullReset).unwrap();
    state.call_writer(|_| ()).unwrap();
    assert!(!state.has_config());
    assert!(root.join("data/adb/vpnhide/core/operations.json").is_file());
    assert!(!root.join("data/adb/modules/vpnhide_core/remove").exists());
    assert!(state.issue_operation_id().is_ok());
}

#[test]
fn stale_context_pending_update_foreign_worker_and_links_preserve_settings() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    let config = root.join("data/system/vpnhide_config.json");
    let original = fs::read(&config).unwrap();
    let file = worker(root);
    let stale = BaseRef {
        revision: state.config_revision() + 1,
    };
    assert_eq!(
        state
            .call_writer(move |s| s.remove_on_writer(73, stale, &file, unsafe { libc::geteuid() }))
            .unwrap(),
        Outcome::Changed
    );
    let foreign = File::open("/proc/self/exe").unwrap();
    assert_eq!(remove(&state, foreign), Outcome::UnverifiedInstall);
    let staged = root.join("data/adb/modules_update/vpnhide_core");
    fs::create_dir_all(&staged).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::PendingUpdate);
    fs::remove_dir(&staged).unwrap();
    let legacy = root.join("data/adb/modules/vpnhide_kpm");
    fs::create_dir(&legacy).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::LegacyModules);
    fs::remove_dir(legacy).unwrap();
    let redirect = root.join("data/adb/vpnhide_kpm");
    symlink(&config, &redirect).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::UnverifiedInstall);
    fs::remove_file(redirect).unwrap();
    symlink(&config, root.join("data/adb/modules/vpnhide_core/remove")).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::UnverifiedInstall);
    assert_eq!(fs::read(config).unwrap(), original);
    assert!(root.join("data/adb/vpnhide/superkey").exists());
    assert!(!state.retired());
}

#[test]
fn unconfirmed_reset_cannot_remove_the_module_or_destroy_the_journal() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    state
        .call_writer(|_| journal::fail_write(2, false))
        .unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::CleanupFailed);
    assert!(root.join("data/system/vpnhide_config.json").exists());
    assert!(root.join("data/adb/vpnhide/core/operations.json").exists());
    assert!(root.join("data/adb/vpnhide/superkey").exists());
    assert!(!root.join("data/adb/modules/vpnhide_core/remove").exists());
    assert!(!state.retired());
}

#[test]
fn reinstall_without_an_activation_does_not_revoke_the_previous_directory() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let module = root.join("data/adb/modules/vpnhide_core");
    fs::create_dir_all(&module).unwrap();
    let (journal, _, _) = crate::native_boot::transition::test_fixture(&module);
    let old = root.join("previous-installation");
    fs::rename(&module, &old).unwrap();
    let state = fixture(root);
    state.engine.store.lock().unwrap().journal = journal;
    assert_eq!(remove(&state, worker(root)), Outcome::PendingReboot);
    assert!(
        old.join(vpnhide_protocol::zygisk_activation::FILE_NAME)
            .exists()
    );
    assert!(module.join("remove").is_file());
}

#[test]
fn unknown_zygisk_grant_refuses_before_deleting_any_settings() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    let module = root.join("data/adb/modules/vpnhide_core");
    let grant = module.join(vpnhide_protocol::zygisk_activation::FILE_NAME);
    fs::write(&grant, b"not our grant").unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::UnverifiedInstall);
    assert!(root.join("data/system/vpnhide_config.json").exists());
    assert!(root.join("data/adb/vpnhide/superkey").exists());
    assert_eq!(fs::read(&grant).unwrap(), b"not our grant");
    assert!(!module.join("remove").exists());
}

#[test]
fn legacy_magisk_umask_is_accepted_only_inside_an_owner_only_parent() {
    let _env = crate::ports::test_env_lock();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let state = fixture(root);
    let adb = root.join("data/adb");
    fs::set_permissions(adb.join("vpnhide"), fs::Permissions::from_mode(0o777)).unwrap();
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::UnverifiedInstall);
    assert!(state.has_config());
    fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::PendingReboot);
}

#[test]
fn in_flight_counter_read_cannot_recreate_the_lock_after_erasure() {
    let _env = crate::ports::test_env_lock();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let state = fixture(root);
    let kpm = root.join("data/adb/vpnhide_kpm");
    let read = || {
        fs::create_dir_all(&kpm).unwrap();
        fs::write(kpm.join("ctl.lock"), []).unwrap();
    };
    state
        .while_installed(|| {
            assert_eq!(remove(&state, worker(root)), Outcome::Busy);
            assert!(state.has_config());
            read();
        })
        .unwrap();
    assert_eq!(remove(&state, worker(root)), Outcome::PendingReboot);
    assert!(state.while_installed(read).is_none());
    assert!(!kpm.exists());
}
