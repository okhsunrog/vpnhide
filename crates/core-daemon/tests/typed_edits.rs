//! The APK submits one atomic field-intent batch; ordinary edits never replace
//! unrelated canonical domains. Test admission, persistence and restart together.

use vpnhide_core_daemon::{CoreState, Publisher};
use vpnhide_core_rpc::CoreCommand;
use vpnhide_core_rpc::{
    BaseRef, CanonicalConfig, ConfigEdit, ConfigToggle, OperationId, PhaseOutcome, StateSnapshot,
    SubmitError,
};

fn toggle(field: ConfigToggle, enabled: bool) -> ConfigEdit {
    ConfigEdit::Toggle { field, enabled }
}

#[test]
fn a_batch_commits_once_merges_unrelated_edits_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.json");
    let journal = dir.path().join("operations.json");
    let load = |epoch| {
        CoreState::load_with_journal(
            Publisher::new(epoch, StateSnapshot::default()),
            config.clone(),
            Some(journal.clone()),
            None,
        )
        .unwrap()
    };
    let state = load(1);
    let id = state.issue_operation_id().unwrap();
    state
        .submit_command(
            id,
            CoreCommand::Import {
                base: BaseRef { revision: 0 },
                config: CanonicalConfig::default(),
                cleanup_legacy: false,
            },
        )
        .unwrap();
    let base = BaseRef { revision: 1 };
    let request = |edit| vpnhide_core_rpc::SaveRequest {
        epoch: 1,
        base,
        edit,
    };
    state
        .save(request(toggle(ConfigToggle::AutoHideName, true)))
        .unwrap();
    let edit = ConfigEdit::Batch {
        edits: vec![
            toggle(ConfigToggle::Debug, true),
            toggle(ConfigToggle::RememberSuperkey, true),
        ],
    };
    state.save(request(edit.clone())).unwrap();
    assert_eq!(
        state.config_revision(),
        3,
        "one revision for the entire batch"
    );
    let current = state.publisher.current().snapshot;
    let value = current.config.unwrap();
    assert!(value.debug && value.settings.remember_superkey && value.settings.auto_hide_vpn_name);
    assert!(current.operations_in_flight.is_empty());
    assert!(!current.mutation_held);
    assert_eq!(current.operations.len(), 1);
    assert!(matches!(
        state.save(request(ConfigEdit::Batch {
            edits: vec![
                toggle(ConfigToggle::Debug, false),
                toggle(ConfigToggle::AutoHideServices, false)
            ]
        })),
        Err(vpnhide_core_rpc::SaveError::Refused(
            SubmitError::Conflict { .. }
        ))
    ));
    state.shutdown();
    let restarted = load(2);
    assert!(matches!(
        restarted.save(request(edit)),
        Err(vpnhide_core_rpc::SaveError::Refused(
            SubmitError::Conflict { .. }
        ))
    ));
    assert_eq!(restarted.snapshot().operations.len(), 1);
    assert_eq!(
        restarted.get_operation_record(id).unwrap().settled,
        Some(PhaseOutcome::Confirmed)
    );
    let after = restarted.publisher.current().snapshot.config.unwrap();
    assert!(
        after.debug && after.settings.auto_hide_vpn_services,
        "no partial batch"
    );
}

#[test]
fn a_batch_cannot_hide_import_repair_or_nested_batches() {
    let state = CoreState::new(Publisher::new(1, StateSnapshot::default()));
    let broad = [
        ConfigEdit::Replace {
            config: CanonicalConfig::default(),
        },
        ConfigEdit::RepairActivation,
        ConfigEdit::Batch { edits: Vec::new() },
    ];
    for edit in broad {
        if !matches!(edit, ConfigEdit::Batch { .. }) {
            assert!(matches!(
                state.save(vpnhide_core_rpc::SaveRequest {
                    epoch: 1,
                    base: BaseRef { revision: 0 },
                    edit: edit.clone(),
                }),
                Err(vpnhide_core_rpc::SaveError::Refused(
                    SubmitError::Rejected { .. }
                ))
            ));
        }
        assert!(matches!(
            state.save(vpnhide_core_rpc::SaveRequest {
                epoch: 1,
                base: BaseRef { revision: 0 },
                edit: ConfigEdit::Batch { edits: vec![edit] }
            }),
            Err(vpnhide_core_rpc::SaveError::Refused(
                SubmitError::Rejected { .. }
            ))
        ));
    }
    assert_eq!(state.config_revision(), 0);
    assert!(state.publisher.current().snapshot.config.is_none());
}

#[test]
fn direct_rpc_import_cannot_bypass_canonical_schema_validation() {
    let state = CoreState::new(Publisher::new(1, StateSnapshot::default()));
    for _ in 0..4 {
        state.issue_operation_id().unwrap();
    }
    assert!(matches!(
        state.submit_command(
            OperationId(1),
            CoreCommand::Import {
                base: BaseRef { revision: 0 },
                config: CanonicalConfig {
                    version: 2,
                    ..CanonicalConfig::default()
                },
                cleanup_legacy: false
            }
        ),
        Err(SubmitError::Rejected { .. })
    ));
    assert_eq!(state.config_revision(), 0);
    assert!(state.get_operation_record(OperationId(1)).is_none());
}

#[test]
fn oversized_normalized_config_is_rejected_before_persist_and_on_load() {
    use vpnhide_core_daemon::config_file;
    use vpnhide_core_rpc::AppConfig;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut candidate = CanonicalConfig::default();
    for i in 0..6300 {
        candidate.apps.insert(
            format!("com.example.a{i:04}"),
            AppConfig {
                java: true,
                ..Default::default()
            },
        );
    }
    let raw = config_file::to_json_string(&candidate);
    assert!(raw.len() < 512 * 1024);
    let state = CoreState::load(
        Publisher::new(1, StateSnapshot::default()),
        path.clone(),
        None,
    )
    .unwrap();
    let id = state.issue_operation_id().unwrap();
    assert!(matches!(
        state.submit_command(
            id,
            CoreCommand::Import {
                base: BaseRef { revision: 0 },
                config: candidate,
                cleanup_legacy: false
            }
        ),
        Err(SubmitError::Rejected { .. })
    ));
    assert!(!path.exists());
    drop(state);
    std::fs::write(&path, &raw).unwrap();
    assert!(
        CoreState::load(
            Publisher::new(2, StateSnapshot::default()),
            path.clone(),
            None
        )
        .is_err()
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
}

#[test]
fn damaged_config_is_never_bootstrapped_or_overwritten_on_load() {
    for raw in [
        "null",
        "[]",
        r#"{"apps":[]}"#,
        r#"{"version":4294967297}"#,
        r#"{"apps":{"com.x":{"native":42}}}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, raw).unwrap();
        assert!(
            CoreState::load(
                Publisher::new(1, StateSnapshot::default()),
                path.clone(),
                None
            )
            .is_err(),
            "{raw}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
    }
}
