//! Host integration: a config whose native target set exceeds backend capacity is refused
//! whole. Save fails with a typed error and nothing is persisted, delivered or recorded;
//! Repair of an over-capacity persisted config writes nothing to the backend and reports
//! a typed outcome. Never a truncated, partially applied target set.

mod common;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Stdio};

use vpnhide_core_client::CoreClient;
use vpnhide_core_daemon::config_file;
use vpnhide_core_rpc::{
    AppConfig, BaseRef, CanonicalConfig, NativeBackend, NativeBootOutcome, NativeRole, OperationId,
    SubmitError,
};
use vpnhide_core_rpc::{
    ApplyError, ApplyState, ReconcileAction, ReconcileOutcome, ReconcileRequest,
};

const CAPACITY: usize = 160;
const BUILTIN_STATUS: &str = "vpnhide 1 status\nbackend 0x4\nkver 0x0\nhooks 0x0\nerror 0x0\n";

struct CoreProcess(Child);

impl Drop for CoreProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn package(i: usize) -> String {
    format!("com.example.p{i:03}")
}

/// A `cmd package` stand-in (builtins only: the test PATH holds nothing else) that knows
/// the app itself and `count` ordinary packages.
fn fake_cmd(path: &Path, count: usize) {
    let mut lines = vec!["package:dev.okhsunrog.vpnhide uid:10123".to_string()];
    lines.extend((0..count).map(|i| format!("package:{} uid:{}", package(i), 10_200 + i)));
    let quoted = lines
        .iter()
        .map(|l| format!("'{l}'"))
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = package ] || exit 64\nshift\nif [ \"$2\" = users ]; then\n  printf 'Users:\\n UserInfo{{0:Owner:13}} running\\n'\nelse\n  printf '%s\\n' {quoted}\nfi\n"
    );
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn config_with(count: usize) -> CanonicalConfig {
    let mut config = CanonicalConfig::default();
    for i in 0..count {
        config.apps.insert(
            package(i),
            AppConfig {
                native: NativeRole {
                    enabled: true,
                    kernel: None,
                    zygisk: None,
                },
                ..Default::default()
            },
        );
    }
    config
}

struct Harness {
    _dir: tempfile::TempDir,
    _child: CoreProcess,
    client: std::sync::Arc<CoreClient>,
    ctl: std::path::PathBuf,
    config_path: std::path::PathBuf,
}

async fn start(initial: &CanonicalConfig, installed: usize) -> Harness {
    start_with_preference(initial, installed, None).await
}

async fn start_with_preference(
    initial: &CanonicalConfig,
    installed: usize,
    preference: Option<NativeBackend>,
) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let ctl = dir.path().join("ctl");
    let config_path = dir.path().join("config.json");
    fs::create_dir_all(dir.path().join("modules")).unwrap();
    // The built-in driver is live and adopted: it is the selected backend.
    fs::write(&ctl, BUILTIN_STATUS).unwrap();
    config_file::write_atomic(&config_path, initial).unwrap();
    fake_cmd(&dir.path().join("cmd"), installed);
    if let Some(backend) = preference {
        let journal = vpnhide_core_daemon::journal::Journal {
            issued_through: 1,
            backend_choice: Some(
                vpnhide_core_daemon::journal::backend_choice::BackendChoiceRecord {
                    inherited: false,
                    revision: 1,
                    operation: OperationId(1),
                    requested_in_boot: "previous-kernel-boot".into(),
                    request: vpnhide_core_rpc::BackendChoiceRequest {
                        expected_revision: 0,
                        choice: vpnhide_core_rpc::BackendChoice::Fixed { backend },
                        acknowledged_warning: None,
                    },
                },
            ),
            ..Default::default()
        };
        vpnhide_core_daemon::journal::write_atomic(
            &config_path.with_file_name("core_operations.json"),
            &journal,
        )
        .unwrap();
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
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = common::connect_ready(&socket, &mut child.0).await;
    common::reserve_operation_ids(&client, 2).await;
    Harness {
        _dir: dir,
        _child: child,
        client,
        ctl,
        config_path,
    }
}

#[tokio::test]
async fn an_over_capacity_save_is_refused_and_writes_nothing() {
    let installed = CAPACITY + 10;
    let h = start(&CanonicalConfig::default(), installed).await;

    use vpnhide_core_rpc::{
        ApplyState, ConfigEdit, SaveError, SaveRequest, config_edit::diff_fields,
    };
    let epoch = h.client.hello().await.unwrap();
    let fits = config_with(5);
    let saved = h
        .client
        .save(SaveRequest {
            epoch,
            base: BaseRef { revision: 1 },
            edit: ConfigEdit::Batch {
                edits: diff_fields(&CanonicalConfig::default(), &fits),
            },
        })
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(saved.native,Some(ApplyState::Applied(id)) if id.backend==NativeBackend::Builtin)
    );
    assert_eq!(saved.revision, 2);
    let applied_wire = fs::read_to_string(&h.ctl).unwrap();
    assert!(
        applied_wire.starts_with("vpnhide 2 config\n"),
        "{applied_wire}"
    );
    let revision = h.client.current().await.unwrap().snapshot.config_revision;

    // One that does not fit is refused at Save, typed, with what to deselect.
    let refused = h
        .client
        .save(SaveRequest {
            epoch,
            base: BaseRef { revision },
            edit: ConfigEdit::Batch {
                edits: diff_fields(&fits, &config_with(installed)),
            },
        })
        .await
        .unwrap();
    let Err(SaveError::Refused(SubmitError::NativeCapacityExceeded(report))) = refused else {
        panic!("expected a capacity refusal, got {refused:?}");
    };
    assert_eq!(report.capacity as usize, CAPACITY);
    assert!(report.total as usize > CAPACITY, "{report:?}");
    let listed: Vec<_> = report.packages.iter().map(|p| p.package.as_str()).collect();
    assert!(listed.contains(&package(installed - 1).as_str()));
    assert!(report.packages.iter().all(|p| !p.uids.is_empty()));

    // No partial write anywhere: the backend keeps the previous policy byte for byte,
    // the durable config and revision are unchanged, and no operation was recorded.
    assert_eq!(fs::read_to_string(&h.ctl).unwrap(), applied_wire);
    assert_eq!(
        config_file::read(&h.config_path).unwrap(),
        Some(fits.clone())
    );
    let published = h.client.current().await.unwrap();
    assert_eq!(published.snapshot.config_revision, revision);
    assert_eq!(published.snapshot.config, Some(fits));
    assert!(published.snapshot.operations.is_empty());
    assert_eq!(h.client.get_operation(OperationId(2)).await.unwrap(), None);
}

#[tokio::test]
async fn repair_of_an_over_capacity_config_reports_it_and_writes_nothing() {
    let installed = CAPACITY + 3;
    // E.g. more clones of selected apps appeared since the config was saved.
    let h = start(&config_with(installed), installed).await;
    let revision = h.client.current().await.unwrap().snapshot.config_revision;

    let startup = h
        .client
        .current()
        .await
        .unwrap()
        .snapshot
        .runtime
        .native
        .boot;
    assert!(matches!(
        startup.as_ref().map(|b| &b.outcome),
        Some(NativeBootOutcome::Selected {
            backend: NativeBackend::Builtin,
            ..
        })
    ));
    let request = ReconcileRequest {
        epoch: h.client.hello().await.unwrap(),
        base: BaseRef { revision },
        action: ReconcileAction::Repair,
    };
    let reply = h.client.reconcile_policy(request).await.unwrap().unwrap();
    let ReconcileOutcome::Complete(result) = reply else {
        panic!("capacity failure must not allocate an operation")
    };
    assert_eq!(
        result.native,
        Some(ApplyState::Failed(ApplyError::NativeCapacityExceeded))
    );
    let snapshot = h.client.current().await.unwrap().snapshot;
    assert!(snapshot.operations.is_empty());
    assert_eq!(snapshot.config_revision, revision);
    assert_eq!(fs::read_to_string(&h.ctl).unwrap(), BUILTIN_STATUS);
    assert_eq!(
        snapshot.runtime.native.boot, startup,
        "a projection failure cannot rewrite startup"
    );
    assert!(
        vpnhide_core_rpc::attachment_policy::AttachmentEvidence::from(&snapshot)
            .configuration_failure
    );
    let delivery = snapshot.runtime.native.delivery().unwrap();
    assert!(matches!(
        delivery.id,
        vpnhide_core_rpc::DeliveryId::Direct(_)
    ));
    assert_eq!(
        delivery.wire_sha256, None,
        "a refused projection has no delivered wire"
    );
    let Some(vpnhide_core_rpc::NativeDeliveryDetail::Capacity(report)) = delivery.detail else {
        panic!("missing capacity report on delivery");
    };
    assert_eq!(report.capacity as usize, CAPACITY);
    assert!(report.total as usize > CAPACITY);
}

#[tokio::test]
async fn save_cannot_overflow_retained_desired_family_even_when_current_wire_fits() {
    // A kernel upgrade may reveal Builtin while retaining an earlier KPM choice.
    // Admission still preserves the desired family's independent byte ceiling.
    let h = start_with_preference(
        &CanonicalConfig::default(),
        CAPACITY,
        Some(NativeBackend::Kpm),
    )
    .await;
    let mut candidate = config_with(CAPACITY - 1);
    for (i, app) in candidate.apps.values_mut().enumerate() {
        // Different masks deliberately defeat compact same-mask grouping.
        let names = [
            "dev_ioctl",
            "sock_ioctl",
            "rtnl_fill_ifinfo",
            "inet_fill_ifaddr",
            "inet6_fill_ifaddr",
            "fib_dump_info",
            "rt6_fill_node",
        ];
        let bits = (i % ((1 << names.len()) - 1)) + 1;
        app.native.kernel = Some(
            names
                .iter()
                .enumerate()
                .filter(|(bit, _)| bits & (1 << bit) != 0)
                .map(|(_, name)| (*name).into())
                .collect(),
        );
    }
    let before = h.client.current().await.unwrap().snapshot;
    let canonical_before = fs::read(&h.config_path).unwrap();
    let ctl_before = fs::read(&h.ctl).unwrap();
    let resolver = vpnhide_activator::parse_pm_packages(
        &(0..CAPACITY)
            .map(|i| format!("package:{} uid:{}\n", package(i), 10_200 + i))
            .collect::<String>(),
    );
    let wire = vpnhide_core_daemon::activation::project_native_wire_with_resolver(
        &candidate,
        NativeBackend::Builtin,
        &resolver,
    )
    .unwrap();
    assert!(
        wire.len()
            <= vpnhide_activator::NativeHookFamily::Builtin
                .limits()
                .wire_bytes
    );
    assert!(wire.len() > vpnhide_activator::NativeHookFamily::Kpm.limits().wire_bytes);
    let refusal = h
        .client
        .submit_command(
            OperationId(2),
            vpnhide_core_rpc::CoreCommand::Import {
                base: BaseRef {
                    revision: before.config_revision,
                },
                config: candidate,
                cleanup_legacy: false,
            },
        )
        .await
        .unwrap();
    assert!(matches!(refusal, Err(SubmitError::Rejected { .. })));
    assert_eq!(fs::read(&h.config_path).unwrap(), canonical_before);
    assert_eq!(fs::read(&h.ctl).unwrap(), ctl_before);
    assert!(
        h.client
            .get_operation(OperationId(2))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        h.client.current().await.unwrap().snapshot.config_revision,
        before.config_revision
    );
}

#[tokio::test]
async fn explicit_repair_reapplies_the_same_policy_without_touching_storage() {
    let h = start(&config_with(2), 2).await;
    let initial = h.client.current().await.unwrap();
    let request = ReconcileRequest {
        epoch: initial.epoch,
        base: BaseRef {
            revision: initial.snapshot.config_revision,
        },
        action: ReconcileAction::Repair,
    };
    let journal = h.config_path.with_file_name("core_operations.json");
    let stored = fs::read(&journal).unwrap();
    let original = fs::read(&h.config_path).unwrap();
    let mut previous = None;
    for _ in 0..2 {
        fs::write(&h.ctl, BUILTIN_STATUS).unwrap();
        let reply = h.client.reconcile_policy(request).await.unwrap().unwrap();
        let ReconcileOutcome::Complete(result) = reply else {
            panic!("unexpected handoff")
        };
        assert!(
            matches!(result.native, Some(ApplyState::Applied(id)) if id.backend == NativeBackend::Builtin)
        );
        assert_eq!(result.revision, request.base.revision);
        assert!(!result.settings_changed);
        let delivery = h
            .client
            .current()
            .await
            .unwrap()
            .snapshot
            .runtime
            .native
            .delivery()
            .unwrap();
        assert!(matches!(
            delivery.id,
            vpnhide_core_rpc::DeliveryId::Direct(_)
        ));
        if let Some(prior) = previous.replace(delivery.clone()) {
            assert_ne!(delivery.id, prior.id);
            assert_eq!(delivery.wire_sha256, prior.wire_sha256);
            assert_eq!(delivery.config_revision, prior.config_revision);
        }
        assert!(
            fs::read_to_string(&h.ctl)
                .unwrap()
                .starts_with("vpnhide 2 config")
        );
        assert!(
            h.client
                .current()
                .await
                .unwrap()
                .snapshot
                .operations
                .is_empty()
        );
        assert_eq!(fs::read(&h.config_path).unwrap(), original);
        assert_eq!(fs::read(&journal).unwrap(), stored);
    }
    assert!(matches!(
        h.client
            .submit_command(
                OperationId(1),
                vpnhide_core_rpc::CoreCommand::RecoverActivation { base: request.base }
            )
            .await
            .unwrap(),
        Err(SubmitError::Rejected { .. })
    ));
    assert_eq!(fs::read(&journal).unwrap(), stored);
}
