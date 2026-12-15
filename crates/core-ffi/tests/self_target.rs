//! Real socket. Only an observed legacy source may require a durable import.
mod common;
use vpnhide_core_daemon::{CoreState, Publisher, effects::EffectPaths, serve};
use vpnhide_core_ffi::*;
use vpnhide_core_rpc::StateSnapshot;

#[test]
fn preparation_and_repair_are_direct_and_a_legacy_import_keeps_its_identity() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("core.sock");
    let (state, _server) = rt.block_on(async {
        let state = CoreState::load_with_journal(
            Publisher::new(19, StateSnapshot::default()),
            dir.path().join("config.json"),
            Some(dir.path().join("journal.json")),
            None,
        )
        .unwrap();
        let legacy = dir.path().join("legacy");
        std::fs::create_dir(&legacy).unwrap();
        state.set_effect_paths(Some(EffectPaths { root: legacy }));
        let server = serve(&socket, state.clone()).unwrap();
        (state, server)
    });
    rt.block_on(async {
        let session = CoreSession::new(socket.display().to_string());
        let journal = dir.path().join("journal.json");
        let before = std::fs::read(&journal).unwrap();
        let prepare = CoreReconcileAction::PrepareSelfTargets;
        for (epoch, base) in [(18, 0), (19, 1)] {
            assert!(matches!(
                session
                    .reconcile_policy(epoch, base, prepare)
                    .await
                    .unwrap(),
                CoreReconcileReply::Complete {
                    result: CoreSaveReply::Refused {
                        reason: CoreSubmitRefusal::Conflict { .. }
                    }
                }
            ));
        }
        for (base, action) in [(0, prepare), (1, prepare), (1, CoreReconcileAction::Repair)] {
            let reply = session.reconcile_policy(19, base, action).await.unwrap();
            assert!(
                matches!(
                    reply,
                    CoreReconcileReply::Complete {
                        result: CoreSaveReply::Saved {
                            revision: 1,
                            settings_changed,
                            native: None,
                            ports: None
                        }
                    } if settings_changed == (base == 0)
                ),
                "{reply:?}"
            );
            assert_eq!(std::fs::read(&journal).unwrap(), before);
            assert!(
                session
                    .read_settled_state()
                    .await
                    .unwrap()
                    .state
                    .operations
                    .is_empty()
            );
        }
        let direct = session.read_settled_state().await.unwrap().state;
        assert!(
            direct
                .config
                .unwrap()
                .apps
                .contains_key(vpnhide_migration_policy::APP_PACKAGE)
        );
        let source = dir.path().join("legacy/data/adb/vpnhide_kmod/targets.txt");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, "org.example.legacy\n").unwrap();
        let reply = session.reconcile_policy(19, 1, prepare).await.unwrap();
        let CoreReconcileReply::RecoveryRequired { command } = reply else {
            panic!("expected legacy import handoff: {reply:?}")
        };
        assert_eq!(
            *command,
            CoreCommand::ImportLegacyTargets { base_revision: 1 }
        );
        assert_eq!(std::fs::read(&journal).unwrap(), before);
        assert!(
            !session
                .read_state()
                .await
                .unwrap()
                .state
                .config
                .unwrap()
                .apps
                .contains_key("org.example.legacy")
        );
        let op = session.allocate_operation_id().await.unwrap();
        assert!(matches!(
            session.submit_command(op, *command).await.unwrap(),
            SubmitReply::Accepted { .. }
        ));
        let (record, current) = common::settled(&session, op).await;
        assert_eq!(record.settled, Some(CorePhaseOutcome::Confirmed));
        assert_eq!(record.phases.len(), 1);
        assert_eq!(record.phases[0].phase, CoreConfigPhase::Persist);
        let config = current.state.config.unwrap();
        assert!(config.apps["org.example.legacy"].native.enabled);
        assert_eq!(
            std::fs::read_to_string(source).unwrap(),
            "org.example.legacy\n"
        );
        let app = &config.apps[vpnhide_migration_policy::APP_PACKAGE];
        assert!(app.java && app.native.enabled && app.hidden && !app.ports);
        let revision = current.state.config_revision;
        drop(session);
        let reconnected = CoreSession::new(socket.display().to_string());
        assert_eq!(
            reconnected.operation(op).await.unwrap().record,
            Some(record)
        );
        assert_eq!(
            reconnected
                .read_state()
                .await
                .unwrap()
                .state
                .config_revision,
            revision
        );
    });
    state.shutdown();
}
