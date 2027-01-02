//! Host integration: core process start -> once-per-boot selection and load -> RPC edit
//! -> delivery to the selected backend only. The child alone receives PATH overrides;
//! no process-global test env mutation. Fake insmod and a regular control file do not
//! establish device/kernel support.

mod common;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Stdio};
use std::time::Duration;

use vpnhide_core_client::CoreClient;
use vpnhide_core_daemon::config_file;
use vpnhide_core_rpc::CoreCommand;
use vpnhide_core_rpc::{
    BaseRef, CanonicalConfig, ConfigPhase, NativeBackend, NativeBootOutcome, NativeSetupHealth,
    OperationId, PhaseOutcome, SelectionMode,
};

struct CoreProcess(Child);

impl Drop for CoreProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Case {
    initial_owner: Option<u32>,
    loaded_owner: u32,
    kmod_module: bool,
    kpm: Option<&'static str>,
    expected: PhaseOutcome,
    expect_insmod: bool,
}

async fn exercise(case: Case, check: impl FnOnce(&NativeBootOutcome)) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let ctl = dir.path().join("ctl");
    let config_path = dir.path().join("config.json");
    let args_path = dir.path().join("load-args");
    let module = dir.path().join("modules/vpnhide_kmod");
    if case.kmod_module {
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join("module.prop"), "id=vpnhide_kmod\n").unwrap();
        fs::write(module.join("vpnhide_kmod.ko"), "fake artifact").unwrap();
    } else {
        fs::create_dir_all(dir.path().join("modules")).unwrap();
    }
    if let Some(owner) = case.initial_owner {
        fs::write(
            &ctl,
            format!("vpnhide 1 status\nbackend 0x{owner:x}\nkver 0x0\nhooks 0x0\nerror 0x0\n"),
        )
        .unwrap();
    }
    // The load-time feature comes from the durable config core starts with.
    let mut initial = CanonicalConfig::default();
    initial
        .settings
        .optional_features
        .insert("filesystem_iface_paths".into());
    config_file::write_atomic(&config_path, &initial).unwrap();
    common::link_host_tool(dir.path(), "cat");
    let insmod = dir.path().join("insmod");
    fs::write(&insmod, "#!/bin/sh\ncat \"$1\" > \"$VPNHIDE_TEST_LOAD_ARGS.payload\" || exit 1\nprintf '%s\\n' \"$@\" > \"$VPNHIDE_TEST_LOAD_ARGS\"\nprintf 'vpnhide 1 status\\nbackend 0x%s\\nkver 0x0\\nhooks 0x0\\nerror 0x0\\n' \"$VPNHIDE_TEST_OWNER\" > \"$VPNHIDE_KMOD_CTL\"\n").unwrap();
    fs::set_permissions(&insmod, fs::Permissions::from_mode(0o700)).unwrap();
    if case.kpm.is_some() {
        let kpatch = dir.path().join("kpatch");
        fs::write(
            &kpatch,
            r#"#!/bin/sh
if [ "$1" = hello ]; then printf 'hello2026\n'; exit 0; fi
if [ "$VPNHIDE_TEST_KPM" = error ]; then exit 1; fi
if [ "$2" = num ]; then
  if [ -n "$VPNHIDE_TEST_KPM" ]; then printf '1\n'; else printf '0\n'; fi
  exit 0
fi
printf '%s\n' "$VPNHIDE_TEST_KPM"
"#,
        )
        .unwrap();
        fs::set_permissions(&kpatch, fs::Permissions::from_mode(0o700)).unwrap();
    }

    let mut child = CoreProcess(
        common::core_command()
            .arg(&socket)
            .env("PATH", dir.path())
            .env("VPNHIDE_CONFIG_PATH", &config_path)
            .env("VPNHIDE_CORE_OWNER_DIR", dir.path().join("owner"))
            .env("VPNHIDE_KMOD_CTL", &ctl)
            .env("VPNHIDE_KERNEL_MODULES", dir.path().join("modules"))
            .env_remove("VPNHIDE_KPM_LOCK")
            .env_remove("VPNHIDE_ZYGISK_MODULE")
            .env_remove("VPNHIDE_BOOT_APPLY")
            .env("VPNHIDE_TEST_LOAD_ARGS", &args_path)
            .env("VPNHIDE_TEST_OWNER", format!("{:x}", case.loaded_owner))
            .env("VPNHIDE_TEST_KPM", case.kpm.unwrap_or_default())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = common::connect_ready(&socket, &mut child.0).await;
    // Selection and loading happened at startup, before any edit.
    if case.expect_insmod {
        let args = fs::read_to_string(&args_path).unwrap();
        let lines: Vec<_> = args.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with(&format!("/proc/{}/fd/", child.0.id())));
        assert_eq!(lines[1], "filesystem_hiding=1");
        assert_eq!(
            fs::read(args_path.with_file_name("load-args.payload")).unwrap(),
            b"fake artifact"
        );
    } else {
        assert!(!args_path.exists(), "core must not insmod");
    }
    common::reserve_operation_ids(&client, 1).await;
    let mut candidate = initial.clone();
    candidate.debug = true;
    let admission = client
        .submit_command(
            OperationId(1),
            CoreCommand::Import {
                base: BaseRef { revision: 1 },
                config: candidate.clone(),
                cleanup_legacy: false,
            },
        )
        .await
        .unwrap();
    let uncertain_load = case.expect_insmod && case.loaded_owner != 0;
    if uncertain_load {
        assert_eq!(admission, Err(vpnhide_core_rpc::SubmitError::Unavailable));
        assert_eq!(config_file::read(&config_path).unwrap(), Some(initial));
        let snapshot = client.current().await.unwrap().snapshot;
        assert!(snapshot.held_resources.contains(&ConfigPhase::Native));
        check(&snapshot.runtime.native.boot.unwrap().outcome);
        assert!(
            fs::read_to_string(&ctl)
                .unwrap()
                .starts_with("vpnhide 1 status\n")
        );
        assert!(
            client
                .get_operation(OperationId(1))
                .await
                .unwrap()
                .is_none()
        );
        return;
    }
    admission.unwrap();
    let record = common::settled(&client, OperationId(1)).await;
    assert_eq!(record.settled, Some(case.expected));
    assert_eq!(record.phases[0].phase, ConfigPhase::Persist);
    assert_eq!(record.phases[0].outcome, PhaseOutcome::Confirmed);
    assert_eq!(record.phases[1].phase, ConfigPhase::Native);
    assert_eq!(record.phases[1].outcome, case.expected);
    assert_eq!(config_file::read(&config_path).unwrap(), Some(candidate));
    // The edit never re-selected: still at most the one boot-time insmod.
    let published = client.current().await.unwrap();
    let boot = published
        .snapshot
        .runtime
        .native
        .boot
        .expect("typed boot status");
    assert!(!boot.boot_id.is_empty());
    check(&boot.outcome);
    if !ctl.exists() {
        return;
    }
    let content = fs::read_to_string(&ctl).unwrap();
    if case.expected == PhaseOutcome::Confirmed {
        assert!(
            content.starts_with("vpnhide 2 config\n"),
            "core delivered policy: {content}"
        );
    } else {
        assert!(
            content.starts_with("vpnhide 1 status\n"),
            "refusal must not overwrite the node"
        );
    }
}

#[tokio::test]
async fn kmod_is_loaded_at_boot_and_receives_policy() {
    let case = Case {
        initial_owner: None,
        loaded_owner: 0,
        kmod_module: true,
        kpm: None,
        expected: PhaseOutcome::Confirmed,
        expect_insmod: true,
    };
    exercise(case, |outcome| {
        assert_eq!(
            *outcome,
            NativeBootOutcome::Selected {
                backend: NativeBackend::Kmod,
                mode: SelectionMode::Loaded,
                filesystem_hiding: Some(true),
            }
        );
    })
    .await;
}

#[tokio::test]
async fn builtin_alone_is_adopted_and_receives_policy() {
    let case = Case {
        initial_owner: Some(4),
        loaded_owner: 0,
        kmod_module: false,
        kpm: None,
        expected: PhaseOutcome::Confirmed,
        expect_insmod: false,
    };
    exercise(case, |outcome| {
        assert!(matches!(
            outcome,
            NativeBootOutcome::Selected {
                backend: NativeBackend::Builtin,
                mode: SelectionMode::Adopted,
                ..
            }
        ));
    })
    .await;
}

#[tokio::test]
async fn builtin_plus_kmod_module_is_a_conflict_and_nothing_is_configured() {
    let case = Case {
        initial_owner: Some(4),
        loaded_owner: 0,
        kmod_module: true,
        kpm: None,
        expected: PhaseOutcome::FailedKnown,
        expect_insmod: false,
    };
    exercise(case, |outcome| {
        assert_eq!(
            *outcome,
            NativeBootOutcome::Conflict {
                installed: vec![NativeBackend::Kmod],
                live: vec![NativeBackend::Builtin],
                staged: vec![],
            }
        );
    })
    .await;
}

#[tokio::test]
async fn wrong_post_load_identity_preserves_saved_intent_and_refuses_delivery() {
    let case = Case {
        initial_owner: None,
        loaded_owner: 4,
        kmod_module: true,
        kpm: None,
        expected: PhaseOutcome::FailedKnown,
        expect_insmod: true,
    };
    exercise(case, |outcome| {
        assert!(matches!(
            outcome,
            NativeBootOutcome::LoadFailed {
                backend: NativeBackend::Kmod,
                ..
            }
        ));
    })
    .await;
}

#[tokio::test]
async fn a_live_kpm_next_to_a_kmod_module_is_a_conflict() {
    let case = Case {
        initial_owner: None,
        loaded_owner: 0,
        kmod_module: true,
        kpm: Some("vpnhide"),
        expected: PhaseOutcome::FailedKnown,
        expect_insmod: false,
    };
    exercise(case, |outcome| {
        assert_eq!(
            *outcome,
            NativeBootOutcome::Conflict {
                installed: vec![NativeBackend::Kmod],
                live: vec![NativeBackend::Kpm],
                staged: vec![],
            }
        );
    })
    .await;
}

#[tokio::test]
async fn positively_identified_unqueryable_kernelpatch_blocks_a_competing_kmod() {
    let case = Case {
        initial_owner: None,
        loaded_owner: 0,
        kmod_module: true,
        kpm: Some("error"),
        expected: PhaseOutcome::FailedKnown,
        expect_insmod: false,
    };
    exercise(case, |outcome| {
        assert!(matches!(outcome, NativeBootOutcome::KpmUnverifiable { .. }));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn production_boot_waits_for_pm_without_blocking_rpc_or_consuming_load_budget() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let ctl = dir.path().join("ctl");
    let journal_path = dir.path().join("operations.json");
    let ready = dir.path().join("pm-ready");
    let seen = dir.path().join("pm-seen");
    let profile = dir.path().join("profile-seen");
    let profile_ready = dir.path().join("profile-ready");
    let config = dir.path().join("config.json");
    config_file::write_atomic(&config, &CanonicalConfig::default()).unwrap();
    vpnhide_artifact_model::fixtures::write_passive_bundle_tree(
        &dir.path().join("modules/vpnhide_core"),
    )
    .unwrap();
    fs::write(
        &ctl,
        "vpnhide 1 status\nbackend 0x4\nkver 0x0\nhooks 0x20003ff\nerror 0x0\n",
    )
    .unwrap();
    let cmd = dir.path().join("cmd");
    fs::write(
        &cmd,
        r#"#!/bin/sh
: > "$VPNHIDE_TEST_PM_SEEN"
[ -f "$VPNHIDE_TEST_PM_READY" ] || exit 1
case "$*" in
    'package list users') printf 'UserInfo{0:Owner:13}\nUserInfo{10:Work:30}\n' ;;
    'package list packages -U --user 10')
        if [ ! -f "$PROFILE_SEEN" ]; then : > "$PROFILE_SEEN"; exit 1; fi
        [ -f "$PROFILE_READY" ] || exit 1
        printf 'package:android uid:1001000\npackage:com.example.notes uid:1010234\n' ;;
    *) printf 'package:android uid:1000\npackage:com.example.notes uid:10234\n' ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&cmd, fs::Permissions::from_mode(0o700)).unwrap();
    let mut child = CoreProcess(
        common::core_command()
            .arg(&socket)
            .env("PATH", dir.path())
            .env("VPNHIDE_CONFIG_PATH", &config)
            .env("VPNHIDE_JOURNAL_PATH", &journal_path)
            .env("VPNHIDE_CORE_OWNER_DIR", dir.path().join("owner"))
            .env("VPNHIDE_KMOD_CTL", &ctl)
            .env("VPNHIDE_KERNEL_MODULES", dir.path().join("modules"))
            .env("VPNHIDE_BOOT_APPLY", "1")
            .env("VPNHIDE_TEST_PM_SEEN", &seen)
            .env("VPNHIDE_TEST_PM_READY", &ready)
            .env("PROFILE_SEEN", &profile)
            .env("PROFILE_READY", &profile_ready)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while !socket.exists() || !seen.exists() {
            assert!(child.0.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let client = CoreClient::connect(&socket);
    let current = tokio::time::timeout(Duration::from_secs(2), client.current())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(current.snapshot.runtime.native.boot.unwrap().outcome, NativeBootOutcome::Unknown { detail } if detail.contains("PackageManager"))
    );
    let journal = vpnhide_core_daemon::journal::read(&journal_path).unwrap();
    assert!(journal.native_startup.is_none());
    assert!(journal.native_load_budget.is_none());
    fs::write(&ready, b"ready").unwrap();
    // At cold boot the owner can already be visible while a subsequent
    // per-user query still fails. No activation has taken place at this point.
    tokio::time::timeout(Duration::from_secs(5), async {
        while !profile.exists() {
            assert!(child.0.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let snapshot = client.current().await.unwrap().snapshot;
    assert!(snapshot.runtime.native.selected().is_none());
    assert_eq!(
        snapshot.native_view().setup,
        NativeSetupHealth::WaitingForPackages
    );
    // Saving a choice while Android starts must not turn a temporary wait
    // into a backend error. Startup eventually applies the latest choice.
    let mut value = vpnhide_core_rpc::AppConfig::default();
    value.native.enabled = true;
    let saved = client
        .save(vpnhide_core_rpc::SaveRequest {
            epoch: current.epoch,
            base: BaseRef {
                revision: snapshot.config_revision,
            },
            edit: vpnhide_core_rpc::ConfigEdit::App {
                pkg: "com.example.notes".into(),
                field: vpnhide_core_rpc::ConfigAppField::Native,
                value,
            },
        })
        .await
        .unwrap()
        .unwrap();
    assert!(saved.settings_changed);
    assert_eq!(
        client.current().await.unwrap().snapshot.native_view().setup,
        NativeSetupHealth::WaitingForPackages
    );
    assert!(
        fs::read_to_string(&ctl)
            .unwrap()
            .starts_with("vpnhide 1 status")
    );
    let journal = vpnhide_core_daemon::journal::read(&journal_path).unwrap();
    assert!(journal.native_startup.is_none());
    assert!(journal.native_load_budget.is_none());
    fs::write(&profile_ready, b"ready").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let journal = vpnhide_core_daemon::journal::read(&journal_path).unwrap();
            if let Some(result) = journal.native_startup.and_then(|attempt| attempt.completed) {
                assert_eq!(result.selection.unwrap().backend, NativeBackend::Builtin);
                // Durable selection can precede the worker's publication.
                let live = client.current().await.unwrap().snapshot;
                if live.runtime.native.applied() == Some(NativeBackend::Builtin) {
                    let wire = vpnhide_protocol::parse_config(&fs::read(&ctl).unwrap()).unwrap();
                    assert_eq!(
                        wire.targets.iter().map(|t| t.uid).collect::<Vec<_>>(),
                        [10234, 1010234]
                    );
                    assert_ne!(
                        live.native_view().setup,
                        NativeSetupHealth::WaitingForPackages
                    );
                    break;
                }
            }
            assert!(child.0.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
