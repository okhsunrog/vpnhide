//! Ownership and conflict behaviour over the real RPC transport: accepted work
//! survives client disconnect; unrelated field edits from two clients merge;
//! same-field stale bases conflict; delayed Native dispatch can be fenced.

mod common;
use std::process::{Child, Stdio};
use std::time::Duration;

use vpnhide_core_client::CoreClient;
use vpnhide_core_rpc::CoreCommand;
use vpnhide_core_rpc::{
    BaseRef, CanonicalConfig, ConfigEdit, ConfigToggle, OperationId, PhaseOutcome, SubmitError,
};

struct CoreProcess(Child);

impl Drop for CoreProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(
    mut command: std::process::Command,
    socket: &std::path::Path,
    config_path: &std::path::Path,
) -> CoreProcess {
    command
        .arg(socket)
        .env("VPNHIDE_CONFIG_PATH", config_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    CoreProcess(command.spawn().unwrap())
}

#[tokio::test]
async fn accepted_edit_survives_client_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let config = dir.path().join("config.json");
    let mut child = spawn(common::paused_core("admission-reply"), &socket, &config);
    let observer = common::connect_ready(&socket, &mut child.0).await;
    let client = CoreClient::connect(&socket);
    let op = client.allocate_operation_id().await.unwrap().unwrap();
    let initial = observer.current().await.unwrap();
    let submit = tokio::spawn(async move {
        client
            .submit_command(
                op,
                CoreCommand::Import {
                    base: BaseRef { revision: 0 },
                    config: CanonicalConfig {
                        debug: true,
                        ..Default::default()
                    },
                    cleanup_legacy: false,
                },
            )
            .await
    });
    // The writer has persisted its intent but has not replied or written
    // the config. Merely sending a request is not proof of admission.
    tokio::time::timeout(Duration::from_secs(8), async {
        let mut current = initial;
        while !current.snapshot.operations.iter().any(|record| {
            record.op == op
                && record.phases.iter().any(|phase| {
                    phase.phase == vpnhide_core_rpc::ConfigPhase::Persist
                        && phase.outcome == PhaseOutcome::Running
                })
        }) {
            current = observer
                .state_since(current.epoch, current.revision)
                .await
                .unwrap();
        }
    })
    .await
    .expect("no durable admission");
    assert!(!config.exists());
    submit.abort();
    assert!(submit.await.unwrap_err().is_cancelled());
    drop(observer);
    common::resume(&mut child.0);
    let client = CoreClient::connect(&socket);
    let record = common::settled(&client, op).await;
    assert_eq!(record.settled, Some(PhaseOutcome::Confirmed));
    assert!(
        vpnhide_core_daemon::config_file::read(&config)
            .unwrap()
            .unwrap()
            .debug
    );
}

#[tokio::test]
async fn two_clients_merge_unrelated_fields_and_conflict_on_same_field() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let config = dir.path().join("config.json");
    let mut child = spawn(common::core_command(), &socket, &config);
    let a = common::connect_ready(&socket, &mut child.0).await;
    common::reserve_operation_ids(&a, 1).await;
    let b = CoreClient::connect(&socket);
    let epoch = a.hello().await.unwrap();
    assert_eq!(b.hello().await.unwrap(), epoch);

    a.submit_command(
        OperationId(1),
        CoreCommand::Import {
            base: BaseRef { revision: 0 },
            config: CanonicalConfig::default(),
            cleanup_legacy: false,
        },
    )
    .await
    .unwrap()
    .unwrap();

    a.save(vpnhide_core_rpc::SaveRequest {
        epoch,
        base: BaseRef { revision: 1 },
        edit: ConfigEdit::Toggle {
            field: ConfigToggle::Debug,
            enabled: true,
        },
    })
    .await
    .unwrap()
    .unwrap();

    // Client B still at revision 1 — unrelated AutoHideName merges.
    b.save(vpnhide_core_rpc::SaveRequest {
        epoch,
        base: BaseRef { revision: 1 },
        edit: ConfigEdit::Toggle {
            field: ConfigToggle::AutoHideName,
            enabled: true,
        },
    })
    .await
    .unwrap()
    .unwrap();

    // Same field with stale base conflicts.
    let conflict = b
        .save(vpnhide_core_rpc::SaveRequest {
            epoch,
            base: BaseRef { revision: 1 },
            edit: ConfigEdit::Toggle {
                field: ConfigToggle::Debug,
                enabled: false,
            },
        })
        .await
        .unwrap();
    assert!(
        matches!(conflict, Err(vpnhide_core_rpc::SaveError::Refused(SubmitError::Conflict { field })) if field == "debug")
    );
}
