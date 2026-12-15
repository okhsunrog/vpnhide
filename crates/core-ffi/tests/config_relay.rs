//! The production typed UniFFI API over a real multiplexed socket. No JSON command
//! facade is involved; canonical JSON is only the daemon's durable storage format.
mod common;
use std::{path::Path, sync::Arc};
use vpnhide_core_daemon::{CoreState, Publisher, ServerHandle, serve};
use vpnhide_core_ffi::*;
use vpnhide_core_rpc::StateSnapshot;

struct Core {
    _runtime: tokio::runtime::Runtime,
    handle: ServerHandle,
    _state: Arc<CoreState>,
}
fn spawn_core(socket: &Path, config: &Path, epoch: u64) -> Core {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (state, handle) = runtime.block_on(async {
        let state = CoreState::load(
            Publisher::new(epoch, StateSnapshot::default()),
            config.to_path_buf(),
            None,
        )
        .unwrap();
        let handle = serve(socket, state.clone()).unwrap();
        (state, handle)
    });
    Core {
        _runtime: runtime,
        handle,
        _state: state,
    }
}
fn accepted(reply: SubmitReply) -> (u64, Option<CoreOperationRecord>, Option<StateReply>) {
    match reply {
        SubmitReply::Accepted { op, record, state } => (op, record, state.map(|state| *state)),
        other => panic!("{other:?}"),
    }
}
fn default_config() -> CoreCanonicalConfig {
    vpnhide_core_rpc::CanonicalConfig::default().into()
}
fn toggle(field: CoreConfigToggle, enabled: bool) -> CoreEdit {
    CoreEdit::Batch {
        edits: vec![CoreFieldEdit::Toggle { field, enabled }],
    }
}

#[test]
fn typed_replace_batch_conflict_deduplication_and_receipts() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let _core = spawn_core(&socket, &dir.path().join("config.json"), 77);
    let session = CoreSession::new(socket.display().to_string());
    rt.block_on(async {
        let initial = session.read_state().await.unwrap();
        assert_eq!(initial.state.epoch, 77);
        assert!(initial.state.config.is_none());
        assert_eq!(initial.connection_generation, 1);
        let op = session.allocate_operation_id().await.unwrap();
        let (accepted_op, _, _) = accepted(
            session
                .submit_edit(
                    op,
                    0,
                    CoreEdit::Replace {
                        config: default_config(),
                    },
                )
                .await
                .unwrap(),
        );
        assert_eq!(accepted_op, op);
        let (record, state) = common::settled(&session, op).await;
        assert_eq!(record.settled, Some(CorePhaseOutcome::Confirmed));
        assert_eq!(state.state.config_revision, 1);
        let batch = CoreEdit::Batch {
            edits: vec![
                CoreFieldEdit::Toggle {
                    field: CoreConfigToggle::DebugSwitch,
                    enabled: true,
                },
                CoreFieldEdit::Toggle {
                    field: CoreConfigToggle::RememberSuperkey,
                    enabled: true,
                },
            ],
        };
        let id = session.allocate_operation_id().await.unwrap();
        accepted(session.submit_edit(id, 1, batch.clone()).await.unwrap());
        let (batch_record, _) = common::settled(&session, id).await;
        assert_eq!(batch_record.settled, Some(CorePhaseOutcome::Confirmed));
        // An unrelated stale edit still merges.
        let other = session.allocate_operation_id().await.unwrap();
        accepted(
            session
                .submit_edit(other, 1, toggle(CoreConfigToggle::AutoHideName, true))
                .await
                .unwrap(),
        );
        let (other_record, _) = common::settled(&session, other).await;
        assert_eq!(other_record.settled, Some(CorePhaseOutcome::Confirmed));
        let conflicting = session.allocate_operation_id().await.unwrap();
        let refused = session
            .submit_edit(
                conflicting,
                1,
                CoreEdit::Batch {
                    edits: vec![
                        CoreFieldEdit::Toggle {
                            field: CoreConfigToggle::DebugSwitch,
                            enabled: false,
                        },
                        CoreFieldEdit::Toggle {
                            field: CoreConfigToggle::AutoHideServices,
                            enabled: false,
                        },
                    ],
                },
            )
            .await
            .unwrap();
        assert!(matches!(
            refused,
            SubmitReply::Refused {
                reason: CoreSubmitRefusal::Conflict { .. }
            }
        ));
        let current = session.read_state().await.unwrap();
        let config = current.state.config.unwrap();
        assert!(config.debug_switch);
        assert!(config.settings.auto_hide_vpn_services);
        assert!(config.settings.auto_hide_vpn_name);
        assert_eq!(current.state.config_revision, 3);
        accepted(session.submit_edit(id, 1, batch).await.unwrap());
        assert!(matches!(
            session
                .submit_edit(id, 1, toggle(CoreConfigToggle::AutoHideName, false))
                .await
                .unwrap(),
            SubmitReply::Refused {
                reason: CoreSubmitRefusal::IdReused
            }
        ));
        let receipt = session.operation(id).await.unwrap();
        assert_eq!(receipt.record.unwrap(), batch_record);
        assert_eq!(session.read_state().await.unwrap().state.config_revision, 3);
        assert!(session.operation(u64::MAX).await.unwrap().record.is_none());
        assert!(matches!(
            session.submit_edit(0, 3, CoreEdit::RepairActivation).await,
            Err(CoreError::InvalidInput { .. })
        ));
    });
}

#[test]
fn long_poll_and_command_share_the_production_connection() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let _core = spawn_core(&socket, &dir.path().join("config.json"), 77);
    let session = CoreSession::new(socket.display().to_string());
    rt.block_on(async {
        let initial = session.read_state().await.unwrap();
        let id = session.allocate_operation_id().await.unwrap();
        let reader = session.clone();
        let poll = tokio::spawn(async move {
            reader
                .await_state(initial.state.epoch, initial.state.revision)
                .await
                .unwrap()
        });
        tokio::task::yield_now().await;
        accepted(
            session
                .submit_edit(
                    id,
                    0,
                    CoreEdit::Replace {
                        config: default_config(),
                    },
                )
                .await
                .unwrap(),
        );
        let update = tokio::time::timeout(std::time::Duration::from_secs(2), poll)
            .await
            .unwrap()
            .unwrap();
        assert!(update.state.revision > initial.state.revision);
        assert_eq!(update.connection_generation, initial.connection_generation);
    });
}

#[test]
fn failure_and_restarted_epoch_are_fenced_by_connection_generation() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let config = dir.path().join("config.json");
    let core = spawn_core(&socket, &config, 77);
    let session = CoreSession::new(socket.display().to_string());
    let first = rt.block_on(session.read_state()).unwrap();
    core.handle.shutdown();
    drop(core);
    let failed = rt.block_on(session.await_state(77, u64::MAX)).unwrap_err();
    let generation = match failed {
        CoreError::Transport { generation, .. } | CoreError::Unavailable { generation, .. } => {
            generation
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(generation, first.connection_generation);
    let _restarted = spawn_core(&socket, &config, 88);
    let next = rt.block_on(session.await_state(77, u64::MAX)).unwrap();
    assert_eq!(next.state.epoch, 88);
    assert!(next.connection_generation > generation);
    assert!(next.state.revision < 100);
}

#[test]
fn absent_core_has_a_typed_unavailable_error() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let session = CoreSession::new(dir.path().join("none.sock").display().to_string());
    assert!(matches!(
        rt.block_on(session.read_state()),
        Err(CoreError::Unavailable { generation: 1, .. })
    ));
}

#[test]
fn imported_port_rules_replace_through_real_writer_without_losing_protocol_ranges() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let path = dir.path().join("config.json");
    let _core = spawn_core(&socket, &path, 91);
    let session = CoreSession::new(socket.display().to_string());
    let raw = include_str!("../../../fixtures/migrations/canonical-port-rule-order.json");
    let imported = parse_canonical_import(raw.into(), "dev.test.self".into()).unwrap();
    let expected = vec![
        CorePortRule {
            protocol: CorePortProtocol::Tcp,
            start: 443,
            end: 445,
        },
        CorePortRule {
            protocol: CorePortProtocol::Udp,
            start: 443,
            end: 445,
        },
        CorePortRule {
            protocol: CorePortProtocol::Tcp,
            start: 8080,
            end: 8080,
        },
    ];
    assert_eq!(
        imported.apps["com.bank"]
            .port_policy
            .as_ref()
            .unwrap()
            .rules,
        expected
    );
    rt.block_on(async {
        let initial = session.read_state().await.unwrap();
        let op = session.allocate_operation_id().await.unwrap();
        accepted(
            session
                .submit_edit(
                    op,
                    initial.state.config_revision,
                    CoreEdit::Replace {
                        config: imported.clone(),
                    },
                )
                .await
                .unwrap(),
        );
        let (record, state) = common::settled(&session, op).await;
        assert_eq!(record.settled, Some(CorePhaseOutcome::Confirmed));
        assert_eq!(state.state.config_revision, 1);
        assert_eq!(state.state.config, Some(imported.clone()));
        let persisted: CoreCanonicalConfig = vpnhide_core_daemon::config_file::read(&path)
            .unwrap()
            .unwrap()
            .into();
        assert_eq!(persisted, imported);
        assert_eq!(
            persisted.apps["com.bank"]
                .port_policy
                .as_ref()
                .unwrap()
                .rules,
            expected
        );
    });
}

#[test]
fn agent_port_intent_persists_through_the_writer_and_forged_invalid_ranges_are_refused() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let path = dir.path().join("config.json");
    let _core = spawn_core(&socket, &path, 92);
    let session = CoreSession::new(socket.display().to_string());
    let intent = |protocol: &str, start, end| CorePortRuleIntent {
        protocol: protocol.into(),
        start,
        end,
    };
    let policy = parse_agent_port_policy(
        "custom".into(),
        None,
        vec![
            intent("UDP", 443, 445),
            intent("tcp", 443, 445),
            intent("udp", 443, 445),
        ],
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        policy.rules,
        [
            CorePortRule {
                protocol: CorePortProtocol::Tcp,
                start: 443,
                end: 445
            },
            CorePortRule {
                protocol: CorePortProtocol::Udp,
                start: 443,
                end: 445
            },
        ]
    );
    let mut config = default_config();
    let mut app: CoreAppConfig = vpnhide_core_rpc::AppConfig::default().into();
    app.ports = true;
    app.port_policy = Some(policy);
    config.apps.insert("com.bank".into(), app);
    rt.block_on(async {
        let op = session.allocate_operation_id().await.unwrap();
        accepted(
            session
                .submit_edit(
                    op,
                    0,
                    CoreEdit::Replace {
                        config: config.clone(),
                    },
                )
                .await
                .unwrap(),
        );
        let (record, state) = common::settled(&session, op).await;
        assert_eq!(record.settled, Some(CorePhaseOutcome::Confirmed));
        assert_eq!(state.state.config, Some(config.clone()));
        assert!(matches!(
            parse_agent_port_policy("custom".into(), None, vec![intent("tcp", -1, 80)]),
            Err(CoreError::InvalidInput { .. })
        ));
        // Root independently checks even a caller bypassing the preview adapter.
        let mut forged = config.clone();
        forged
            .apps
            .get_mut("com.bank")
            .unwrap()
            .port_policy
            .as_mut()
            .unwrap()
            .rules[0]
            .start = 0;
        let second = session.allocate_operation_id().await.unwrap();
        assert!(matches!(
            session
                .submit_edit(
                    second,
                    state.state.config_revision,
                    CoreEdit::Replace { config: forged }
                )
                .await
                .unwrap(),
            SubmitReply::Refused { .. }
        ));
        let persisted: CoreCanonicalConfig = vpnhide_core_daemon::config_file::read(&path)
            .unwrap()
            .unwrap()
            .into();
        assert_eq!(persisted, config);
        assert_eq!(
            session.read_state().await.unwrap().state.config_revision,
            state.state.config_revision
        );
    });
}

#[test]
fn ordinary_save_returns_settled_state_without_a_journal_identity() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let path = dir.path().join("config.json");
    vpnhide_core_daemon::config_file::write_atomic(&path, &Default::default()).unwrap();
    let _core = spawn_core(&socket, &path, 19);
    let session = CoreSession::new(socket.display().to_string());
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let edit = CoreFieldEdit::Toggle {
            field: CoreConfigToggle::AutoHideName,
            enabled: true,
        };
        let saved = session
            .save_fields(19, 1, vec![edit.clone()])
            .await
            .unwrap();
        assert_eq!(
            saved,
            CoreSaveReply::Saved {
                revision: 2,
                native: None,
                ports: None,
                ipv4: None,
                ipv6: None
            }
        );
        let snapshot = session.read_settled_state().await.unwrap().state;
        assert_eq!(snapshot.config_revision, 2);
        assert!(snapshot.config.unwrap().settings.auto_hide_vpn_name);
        assert!(snapshot.operations.is_empty());
        assert!(matches!(
            session.save_fields(18, 2, vec![edit]).await.unwrap(),
            CoreSaveReply::Refused {
                reason: CoreSubmitRefusal::Conflict { .. }
            }
        ));
        assert_eq!(session.allocate_operation_id().await.unwrap(), 1);
    });
}
