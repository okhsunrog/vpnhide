use super::*;
use crate::journal::{
    self, CommandIntent, Journal, JournalEntry,
    backend_choice::{BackendChoiceRecord, reconcile_directory},
};
use std::os::unix::fs::symlink;
use vpnhide_core_rpc::{
    BackendChoice, BaseRef, ConfigPhase, NativeBackend, OperationId, OperationRecord, PhaseRecord,
    ZygiskChoiceWarning,
};

fn uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn choice(enabled: bool, rev: u64) -> BackendChoiceRequest {
    BackendChoiceRequest {
        expected_revision: rev,
        choice: if enabled {
            BackendChoice::Fixed {
                backend: NativeBackend::Zygisk,
            }
        } else {
            BackendChoice::Fixed {
                backend: NativeBackend::Kpm,
            }
        },
        acknowledged_warning: enabled.then_some(ZygiskChoiceWarning::ProcessInjectionV1),
    }
}

fn source() -> (tempfile::TempDir, ProjectionPaths) {
    let (root, prepared) = super::super::tests::fixture();
    let paths = prepared.paths.clone();
    fs::remove_dir_all(paths.source().join("bin")).unwrap();
    fs::write(
        paths.source().join("module.prop"),
        "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
    )
    .unwrap();
    (root, paths)
}
fn prepare(paths: &ProjectionPaths, on: bool) -> io::Result<PreparedSwitch> {
    PreparedSwitch::prepare_owned(
        paths.clone(),
        on,
        File::open(paths.source().join("vpnhide-core"))?,
        uid(),
    )
}
fn begin(paths: &ProjectionPaths, change: &PreparedSwitch, store: &mut Journal) {
    let revision = store.backend_choice.as_ref().map_or(0, |r| r.revision);
    let request = choice(!change.withdrawing(), revision);
    begin_request(paths, change, store, request)
}
fn begin_request(
    paths: &ProjectionPaths,
    change: &PreparedSwitch,
    store: &mut Journal,
    request: BackendChoiceRequest,
) {
    let op = OperationId(store.issued_through + 1);
    store.issued_through = op.0;
    store.upsert(JournalEntry {
        base: BaseRef { revision: 0 },
        admission: Some(journal::Admission {
            from_revision: 0,
            commit_revision: 0,
            writes: vec![],
        }),
        command: Some(CommandIntent::StageBackendChoice {
            request,
            directory: Some(Box::new(change.pending.clone())),
        }),
        record: OperationRecord {
            op,
            phases: vec![PhaseRecord {
                phase: ConfigPhase::Maintenance,
                outcome: PhaseOutcome::Running,
            }],
            settled: None,
            ports: None,
        },
        maintenance: None,
        maintenance_report: None,
        superseded_by: None,
        superseded_phases: vec![],
        finalized_unknown: false,
        legacy_edit: None,
        candidate: None,
        native_intent: None,
    });
    journal::write_atomic(&paths.persistent.join("operations.json"), store).unwrap();
}

fn old_module(paths: &ProjectionPaths, id: &str) -> PathBuf {
    let dir = paths.root.join("data/adb/modules").join(id);
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("module.prop"),
        format!("id={id}\nauthor=okhsunrog\nversion=v1.3.1\n"),
    )
    .unwrap();
    fs::write(dir.join("service.sh"), "old boot service").unwrap();
    if id == "vpnhide_zygisk" {
        fs::create_dir(dir.join(LIVE)).unwrap();
        fs::write(dir.join("zygisk/arm64-v8a.so"), "old library").unwrap();
    }
    dir
}

#[test]
fn standalone_zygisk_with_ports_can_move_to_either_destination_after_verification() {
    for enable in [true, false] {
        let (_root, paths) = source();
        let old = old_module(&paths, "vpnhide_zygisk");
        let ports = old_module(&paths, "vpnhide_ports");
        let switch = prepare(&paths, enable).unwrap();
        let mut journal = Journal::default();
        let request = choice(enable, 0);
        begin_request(&paths, &switch, &mut journal, request.clone());
        assert!(!old.join("remove").exists() && !ports.join("disable").exists());
        switch.apply(&mut journal).unwrap();
        assert_eq!(journal.backend_choice.as_ref().unwrap().request, request);
        assert_eq!(paths.source().join(LIVE).is_dir(), enable);
        for d in [old, ports] {
            assert!(d.join("remove").is_file() && d.join("disable").is_file());
            assert_eq!(
                fs::read_to_string(d.join("service.sh")).unwrap(),
                "old boot service"
            );
        }
        assert!(journal::backend_choice::validate_entries(&journal));
    }
}

#[test]
fn legacy_markers_resume_from_a_persisted_intent_without_changing_discovery() {
    let (_root, paths) = source();
    let old = old_module(&paths, "vpnhide_zygisk");
    let ports = old_module(&paths, "vpnhide_ports");
    let switch = prepare(&paths, false).unwrap();
    let mut journal = Journal::default();
    begin_request(&paths, &switch, &mut journal, choice(false, 0));
    let file = paths.persistent.join("operations.json");
    drop(switch);
    fs::write(old.join("disable"), "").unwrap();
    let mut restored = journal::read(&file).unwrap();
    reconcile_directory(&mut restored, Some(&paths.root), uid()).unwrap();
    assert_eq!(
        restored.backend_choice.as_ref().unwrap().request,
        choice(false, 0)
    );
    assert!(!paths.source().join(LIVE).exists());
    for dir in [old, ports] {
        assert!(dir.join("remove").exists() && dir.join("disable").exists());
    }
    journal::write_atomic(&file, &restored).unwrap();
    let mut again = journal::read(&file).unwrap();
    reconcile_directory(&mut again, Some(&paths.root), uid()).unwrap();
    assert_eq!(again, restored);
}

#[test]
fn ambiguous_or_changed_standalone_installations_are_left_alone() {
    for fault in ["mixed", "staged", "foreign", "changed", "replaced-core"] {
        let (_root, paths) = source();
        let old = old_module(&paths, "vpnhide_zygisk");
        let ports = old_module(&paths, "vpnhide_ports");
        match fault {
            "mixed" => {
                let other = old_module(&paths, "vpnhide_kmod");
                fs::write(other.join("vpnhide_kmod.ko"), "old kernel module").unwrap();
            }
            "staged" => {
                let dest = paths.root.join("data/adb/modules_update/vpnhide_ports");
                fs::create_dir_all(&dest).unwrap();
                fs::copy(ports.join("module.prop"), dest.join("module.prop")).unwrap();
            }
            "foreign" => fs::write(
                ports.join("module.prop"),
                "id=vpnhide_ports\nauthor=other\n",
            )
            .unwrap(),
            _ => {
                let mut journal = Journal::default();
                let switch = prepare(&paths, false).unwrap();
                begin_request(&paths, &switch, &mut journal, choice(false, 0));
                let path = if fault == "changed" {
                    ports.join("service.sh")
                } else {
                    paths.source().join("vpnhide-core")
                };
                fs::write(path, "modified").unwrap();
                assert!(switch.require_fresh().is_err());
                assert!(reconcile_directory(&mut journal, Some(&paths.root), uid()).is_err());
                assert!(journal.backend_choice.is_none());
            }
        }
        if matches!(fault, "mixed" | "staged" | "foreign") {
            assert!(prepare(&paths, true).is_err());
            assert!(prepare(&paths, false).is_err());
        }
        for dir in [old, ports] {
            assert!(!dir.join("remove").exists() && !dir.join("disable").exists());
        }
    }
}

#[test]
fn directory_crash_readback_uses_the_rename_in_both_directions() {
    for enabled in [true, false] {
        for phase in ["intent", "partial", "renamed", "confirmed"] {
            let (_root, paths) = source();
            let file = paths.persistent.join("operations.json");
            let mut store = Journal::default();
            if !enabled {
                let first = prepare(&paths, true).unwrap();
                begin(&paths, &first, &mut store);
                first.apply(&mut store).unwrap();
                assert!(selected(&store));
            }
            let switch = prepare(&paths, enabled).unwrap();
            let original = store.backend_choice.clone();
            begin(&paths, &switch, &mut store);
            match phase {
                "intent" => (),
                "partial" if enabled => {
                    fs::create_dir(paths.source().join(TEMP)).unwrap();
                    fs::write(paths.source().join(TEMP).join("arm64-v8a.so"), b"partial").unwrap();
                }
                "partial" => {
                    change(&switch.directory, uid(), false, || Ok(())).unwrap();
                    fs::remove_file(paths.source().join(TEMP).join("arm64-v8a.so")).unwrap();
                }
                "renamed" => change(&switch.directory, uid(), enabled, || Ok(())).unwrap(),
                "confirmed" => {
                    switch.apply(&mut store).unwrap();
                    journal::write_atomic(&file, &store).unwrap();
                }
                _ => unreachable!(),
            }
            let changed =
                phase == "renamed" || phase == "confirmed" || (!enabled && phase == "partial");
            let mut recovered = journal::read(&file).unwrap();
            reconcile_directory(&mut recovered, Some(&paths.root), uid()).unwrap();
            let op = OperationId(recovered.issued_through);
            let status = recovered.get(op).unwrap().record.settled;
            assert_eq!(
                status,
                Some(if changed {
                    PhaseOutcome::Confirmed
                } else {
                    PhaseOutcome::FailedKnown
                })
            );
            if !changed {
                assert_eq!(recovered.backend_choice, original);
            }
            assert_eq!(
                selected(&recovered),
                if changed { enabled } else { !enabled }
            );
            assert_eq!(
                pending_entry(&recovered, &paths.boot().unwrap()),
                selected(&recovered)
            );
            assert!(!pending_entry(
                &recovered,
                "22222222-2222-2222-2222-222222222222"
            ));
            assert_eq!(selected(&recovered), paths.source().join(LIVE).exists());
            assert!(!paths.source().join(TEMP).exists());
            assert!(!switch_pending(&recovered));
            assert!(!paths.active().exists() && !paths.staged().exists());
            assert!(!paths.root.join("data/adb/dispatch-count").exists());
            journal::write_atomic(&file, &recovered).unwrap();
            let mut again = journal::read(&file).unwrap();
            reconcile_directory(&mut again, Some(&paths.root), uid()).unwrap();
            assert_eq!(again, recovered);
        }
    }
}

#[test]
fn changed_installation_and_foreign_entries_cannot_confirm_or_be_removed() {
    for fault in [
        "binary", "tamper", "extra", "symlink", "manager", "disable", "unowned",
    ] {
        let (_root, paths) = source();
        let mut store = Journal::default();
        let switch = prepare(&paths, true).unwrap();
        begin(&paths, &switch, &mut store);
        let root = paths.source();
        if matches!(fault, "manager" | "disable" | "unowned") {
            match fault {
                "manager" => {
                    fs::create_dir_all(paths.root.join("data/adb/modules_update/vpnhide_core"))
                        .unwrap()
                }
                "disable" => fs::write(root.join("disable"), "").unwrap(),
                _ => fs::create_dir_all(paths.active()).unwrap(),
            }
            assert!(switch.require_fresh().is_err());
            assert!(prepare(&paths, true).is_err());
            continue;
        }
        change(&switch.directory, uid(), true, || Ok(())).unwrap();
        let library = root.join("zygisk/arm64-v8a.so");
        match fault {
            "binary" => {
                let bytes = fs::read(root.join("vpnhide-core")).unwrap();
                fs::rename(root.join("vpnhide-core"), root.join("original")).unwrap();
                fs::write(root.join("vpnhide-core"), bytes).unwrap();
                fs::set_permissions(root.join("vpnhide-core"), fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
            "tamper" => fs::write(&library, "tampered").unwrap(),
            "extra" => fs::write(root.join("zygisk/foreign.so"), "unknown").unwrap(),
            "symlink" => {
                fs::remove_file(&library).unwrap();
                symlink(root.join("payloads/zygisk/arm64-v8a.so"), &library).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            reconcile_directory(&mut store, Some(&paths.root), uid()).is_err(),
            "{fault}"
        );
        assert!(store.backend_choice.is_none() && switch_pending(&store));
        assert!(root.join(LIVE).exists());
        if fault != "binary" {
            assert!(prepare(&paths, false).is_err(), "{fault}");
        }
    }
}

#[test]
fn update_uses_only_incoming_bytes_and_carries_no_old_grant() {
    use sha2::{Digest, Sha256};
    let (_root, paths, mut journal, incoming) = super::super::install::tests::fixture();
    let running = File::open(incoming.join("vpnhide-core")).unwrap();
    let live = paths.source();
    let auth = live.join(vpnhide_protocol::zygisk_activation::FILE_NAME);
    let old_grant = fs::read(&auth).unwrap();
    assert!(stage_update(&paths, &incoming, &running, &journal, uid()).is_err());
    journal.backend_choice = Some(BackendChoiceRecord {
        inherited: false,
        revision: 1,
        request: choice(true, 0),
        operation: OperationId(7),
        requested_in_boot: paths.boot().unwrap(),
    });
    let path = paths.persistent.join("operations.json");
    journal::write_atomic(&path, &journal).unwrap();
    assert!(
        stage_update(
            &paths,
            &incoming,
            &File::open(live.join("vpnhide-core")).unwrap(),
            &journal,
            uid()
        )
        .is_err()
    );
    let manifest = incoming.join("payloads/manifest.json");
    let mut data = crate::payloads::Manifest::parse(&fs::read(&manifest).unwrap()).unwrap();
    for payload in &mut data.payloads {
        if let PayloadKind::Zygisk { .. } = payload.implementation {
            let lib = incoming.join(payload.implementation.relative_path().unwrap());
            let mut bytes = fs::read(&lib).unwrap();
            bytes.extend_from_slice(b"updated");
            payload.bytes = bytes.len() as u64;
            payload.sha256 = format!("{:x}", Sha256::digest(&bytes));
            fs::write(lib, bytes).unwrap();
        }
    }
    fs::write(manifest, serde_json::to_vec(&data).unwrap()).unwrap();
    stage_update(&paths, &incoming, &running, &journal, uid()).unwrap();
    for name in names() {
        let now = fs::read(incoming.join(LIVE).join(&name)).unwrap();
        assert_eq!(
            now,
            fs::read(incoming.join("payloads/zygisk").join(&name)).unwrap()
        );
        assert_ne!(now, fs::read(live.join(LIVE).join(name)).unwrap());
    }
    assert_eq!(journal::read(&path).unwrap(), journal);
    assert_eq!(fs::read(auth).unwrap(), old_grant);
    assert!(
        !incoming
            .join(vpnhide_protocol::zygisk_activation::FILE_NAME)
            .exists()
    );
    assert!(!paths.staged().exists());
}

#[test]
fn expired_exact_grant_is_recognized_without_authorizing_this_boot() {
    let (_root, paths, journal, _) = super::super::install::tests::fixture();
    let target = crate::zygisk::ZygiskTarget::open(&paths.source()).unwrap();
    assert!(
        target
            .prior_authority(&crate::journal::Journal::default())
            .is_err()
    );
    assert_eq!(
        target.prior_authority(&journal).unwrap(),
        journal.zygisk_authority
    );
    assert!(
        target
            .read_authorized("22222222-2222-2222-2222-222222222222")
            .is_err()
    );
    fs::write(
        paths
            .source()
            .join(vpnhide_protocol::zygisk_activation::FILE_NAME),
        "bad",
    )
    .unwrap();
    assert!(target.prior_authority(&journal).is_err());
}

#[test]
fn withdrawal_preserves_the_same_live_owner_only_until_reboot() {
    use crate::journal::{NativeStartup, NativeStartupResult};
    use crate::native_boot::{NativeBoot, NativeEnv, Selection, selected_outcome};
    use crate::zygisk::installation::Installation;
    use vpnhide_core_rpc::SelectionMode;
    let (_root, paths, mut journal, _) = super::super::install::tests::fixture();
    let boot = paths.boot().unwrap();
    let module = paths.source();
    let mut env = NativeEnv::from_env(Some(paths.root.join("ctl"))).unwrap();
    env.boot_id_path = paths.root.join("proc/sys/kernel/random/boot_id");
    let selection = Selection {
        backend: NativeBackend::Zygisk,
        mode: SelectionMode::Authorized,
        filesystem_hiding: None,
    };
    let mut status = NativeBoot::blocked(env, 1, "fixture".into()).status;
    status.outcome = selected_outcome(selection);
    journal.native_startup = Some(NativeStartup {
        boot_id: boot.clone(),
        config_revision: 1,
        filesystem_hiding: false,
        intent: None,
        repair_op: None,
        completed: Some(NativeStartupResult {
            status,
            selection: Some(selection),
            rejection: None,
        }),
    });
    let registry = Installation::default();
    registry.configure(module.clone(), boot.clone(), 1);
    fs::remove_dir_all(module.join(LIVE)).unwrap();
    registry.retain_withdrawing_owner(&journal);
    assert!(
        registry.target(&module).is_err(),
        "removal is not withdrawal"
    );
    journal.backend_choice = Some(BackendChoiceRecord {
        inherited: false,
        revision: 1,
        request: choice(false, 0),
        operation: OperationId(7),
        requested_in_boot: boot.clone(),
    });
    let auth = journal.zygisk_authority.take().unwrap();
    registry.retain_withdrawing_owner(&journal);
    assert!(registry.target(&module).is_err());
    journal.zygisk_authority = Some(auth.clone());
    registry.retain_withdrawing_owner(&journal);
    let retained = registry.target(&module).unwrap();
    retained.require_authorization(&auth).unwrap();
    let catalog = Catalog::open(&module).unwrap();
    assert!(registry.verified_recipient(&catalog).unwrap().is_none());
    assert!(!module.join(LIVE).exists());
    let other_boot = "22222222-2222-2222-2222-222222222222";
    let mut changed = retained.read_authorized(&boot).unwrap().unwrap();
    changed.boot_id = other_boot.into();
    assert!(retained.publish_authorized(&changed).is_err());
    retained.require_authorization(&auth).unwrap();
    fs::write(module.join("disable"), "").unwrap();
    assert!(registry.target(&module).is_err());
    fs::remove_file(module.join("disable")).unwrap();
    registry.configure(module.clone(), other_boot.into(), 2);
    registry.retain_withdrawing_owner(&journal);
    assert!(registry.target(&module).is_err());
}

#[test]
fn direct_policy_requires_the_installed_pair_but_no_app_callback() {
    use crate::zygisk::installation::Installation;
    use vpnhide_protocol::zygisk_activation::Authorization;

    let (_root, paths) = source();
    let module = paths.source();
    let boot = paths.boot().unwrap();
    let catalog = Catalog::open(&module).unwrap();
    let installation = Installation::default();
    installation.configure(module.clone(), boot.clone(), 1);
    assert!(installation.verified_recipient(&catalog).is_err());

    let mut journal = Journal::default();
    let enter = prepare(&paths, true).unwrap();
    begin(&paths, &enter, &mut journal);
    enter.apply(&mut journal).unwrap();
    assert!(installation.verified_recipient(&catalog).unwrap().is_none());
    let target = installation.target(&module).unwrap();
    assert!(target.prior_authority(&journal).unwrap().is_none());
    let auth = Authorization {
        boot_id: boot.clone(),
        generation: 7,
        wire: vpnhide_protocol::format_config(false, 0, &[]),
    };
    target.publish_authorized(&auth).unwrap();
    assert_eq!(target.read_authorized(&boot).unwrap().as_ref(), Some(&auth));
    // A syntactically valid file alone never becomes a writer-owned grant.
    assert!(target.prior_authority(&journal).is_err());
    assert!(target.read_authorized("other-boot").is_err());

    for name in names() {
        let live = module.join(LIVE).join(&name);
        let good = fs::read(&live).unwrap();
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&live, &bad).unwrap();
        assert!(
            installation.verified_recipient(&catalog).is_err(),
            "{name} changed"
        );
        fs::remove_file(&live).unwrap();
        assert!(
            installation.verified_recipient(&catalog).is_err(),
            "{name} missing"
        );
        symlink(module.join("payloads/zygisk").join(&name), &live).unwrap();
        assert!(
            installation.verified_recipient(&catalog).is_err(),
            "{name} redirected"
        );
        fs::remove_file(&live).unwrap();
        fs::write(&live, &good).unwrap();
        assert!(installation.verified_recipient(&catalog).is_ok());
    }
    fs::write(module.join(LIVE).join("extra.so"), b"other").unwrap();
    assert!(installation.verified_recipient(&catalog).is_err());
}

#[test]
fn magisk_unloaded_marker_does_not_trap_a_user_in_a_failed_backend() {
    let (_root, paths) = source();
    let mut store = Journal::default();
    let enter = prepare(&paths, true).unwrap();
    begin(&paths, &enter, &mut store);
    enter.apply(&mut store).unwrap();
    let marker = paths.source().join("zygisk/unloaded");
    fs::write(&marker, b"foreign bytes").unwrap();
    assert!(prepare(&paths, false).is_err());
    fs::remove_file(&marker).unwrap();
    symlink(paths.source().join("module.prop"), &marker).unwrap();
    assert!(prepare(&paths, false).is_err());
    fs::remove_file(&marker).unwrap();
    fs::write(&marker, b"").unwrap();
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(prepare(&paths, false).is_err());
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).unwrap();
    let exit = prepare(&paths, false).unwrap();
    begin(&paths, &exit, &mut store);
    exit.apply(&mut store).unwrap();
    assert!(!selected(&store));
    assert!(!marker.exists() && !paths.source().join(TEMP).exists());
}

#[test]
fn reinstall_explicit_zygisk_after_manager_removal() {
    verify_reinstallation(false);
}

#[test]
fn reinstall_explicit_zygisk_with_apatch_empty_directory() {
    verify_reinstallation(true);
}

fn verify_reinstallation(apatch: bool) {
    let (_root, paths, mut journal, incoming) = super::super::install::tests::fixture();
    let previous = paths.boot().unwrap();
    journal.backend_choice = Some(BackendChoiceRecord {
        inherited: false,
        revision: 1,
        request: choice(true, 0),
        operation: OperationId(7),
        requested_in_boot: previous,
    });
    let path = paths.persistent.join("operations.json");
    journal::write_atomic(&path, &journal).unwrap();
    let config = paths.root.join("data/system/vpnhide_config.json");
    let original_config = fs::read(&config).unwrap();
    let persistent_before = fs::read(&path).unwrap();
    let original = paths.source();
    assert!(original.starts_with(_root.path()));
    fs::remove_dir_all(&original).unwrap();
    if apatch {
        fs::DirBuilder::new().mode(0o700).create(&original).unwrap();
    }
    fs::write(
        paths.root.join("proc/sys/kernel/random/boot_id"),
        "33333333-3333-3333-3333-333333333333",
    )
    .unwrap();
    let running = File::open(incoming.join("vpnhide-core")).unwrap();
    let retained = journal::read(&path).unwrap();
    assert!(selected(&retained));
    assert!(!switch_pending(&retained));
    assert!(!retained.has_unknown());
    let result = stage_update(&paths, &incoming, &running, &retained, uid());
    assert_eq!(fs::read(&path).unwrap(), persistent_before);
    assert_eq!(fs::read(&config).unwrap(), original_config);
    result
        .expect("reinstall must work after a removal and a boot with the previous explicit choice");
    if apatch {
        assert_eq!(fs::read_dir(&original).unwrap().count(), 0);
    } else {
        assert!(!original.exists());
    }
    for name in names() {
        assert_eq!(
            fs::read(incoming.join(LIVE).join(&name)).unwrap(),
            fs::read(incoming.join("payloads/zygisk").join(name)).unwrap()
        );
    }
    assert!(
        !incoming
            .join(vpnhide_protocol::zygisk_activation::FILE_NAME)
            .exists()
    );
}

#[test]
fn reinstall_is_not_a_way_to_replace_an_unverified_source_or_infer_consent() {
    for fault in [
        "same-boot",
        "no-choice",
        "inherited",
        "self-exposure",
        "public-empty",
        "untrusted-empty",
        "foreign",
        "remove-marker",
        "broken",
        "legacy",
        "managed",
        "stage",
        "wrong-executable",
        "symlink",
    ] {
        let (_root, paths, mut journal, incoming) = super::super::install::tests::fixture();
        let mut request = choice(true, 0);
        if fault == "inherited" {
            request.acknowledged_warning = None;
        }
        journal.backend_choice = (fault != "no-choice").then(|| BackendChoiceRecord {
            inherited: fault == "inherited",
            revision: 1,
            request,
            operation: OperationId(7),
            requested_in_boot: paths.boot().unwrap(),
        });
        let old = paths.source();
        let preserved = _root.path().join("archived");
        fs::rename(&old, &preserved).unwrap();
        if fault != "same-boot" {
            fs::write(
                paths.root.join("proc/sys/kernel/random/boot_id"),
                "33333333-3333-3333-3333-333333333333",
            )
            .unwrap();
        }
        match fault {
            "self-exposure" => journal.note_zygisk_exposure(&paths.boot().unwrap()),
            "public-empty" | "untrusted-empty" => {
                fs::create_dir(&old).unwrap();
                let mode = if fault == "public-empty" {
                    0o755
                } else {
                    0o777
                };
                fs::set_permissions(&old, fs::Permissions::from_mode(mode)).unwrap();
            }
            "foreign" | "remove-marker" => {
                fs::DirBuilder::new().mode(0o700).create(&old).unwrap();
                let entry = if fault == "foreign" {
                    "foreign.so"
                } else {
                    "remove"
                };
                fs::write(old.join(entry), []).unwrap();
            }
            "broken" => {
                fs::create_dir(&old).unwrap();
                fs::copy(preserved.join("module.prop"), old.join("module.prop")).unwrap();
            }
            "legacy" => {
                fs::create_dir_all(paths.root.join("data/adb/modules/vpnhide_zygisk")).unwrap()
            }
            "managed" => fs::create_dir_all(paths.active()).unwrap(),
            "stage" => fs::create_dir_all(paths.staged()).unwrap(),
            "symlink" => symlink(&preserved, &old).unwrap(),
            _ => {}
        }
        let state = paths.persistent.join("operations.json");
        journal::write_atomic(&state, &journal).unwrap();
        let content = fs::read(&state).unwrap();
        let file = if fault == "wrong-executable" {
            preserved.join("vpnhide-core")
        } else {
            incoming.join("vpnhide-core")
        };
        let result = stage_update(
            &paths,
            &incoming,
            &File::open(file).unwrap(),
            &journal,
            uid(),
        );
        assert!(result.is_err(), "unexpected acceptance of {fault}");
        assert!(!incoming.join(LIVE).exists(), "{fault}");
        assert_eq!(fs::read(&state).unwrap(), content, "{fault}");
    }
}
