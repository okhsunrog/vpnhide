//! Prepare the managed diagnostic target under the same writer as Save.
//! Legacy import still needs its source-bound recovery evidence.
use super::save::Reconcile;
use super::*;
use vpnhide_core_rpc::{SaveError, SaveResult};
use vpnhide_migration_policy::{APP_PACKAGE, ImportMode, apply, has_user_apps, with_self_target};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetSource {
    Canonical,
    Fresh,
    Legacy,
}

impl ConfigStore {
    /// A 1.x file can contain only the managed role and still need a first
    /// import. Once Core has committed settings, an empty selection is also
    /// user intent. Never rebuild it from retained 0.x files on restart.
    fn canonical_targets(&self) -> bool {
        self.config.as_ref().is_some_and(|config| {
            self.bootstrap_revision != Some(self.config_revision)
                || has_user_apps(config, APP_PACKAGE)
        })
    }
}

impl CoreState {
    /// Inspect files outside the writer. Actual import, if needed, captures and
    /// verifies the sources again with a durable identity.
    pub(super) fn target_source(&self, base: BaseRef) -> Result<TargetSource, SubmitError> {
        {
            let store = self.engine.store.lock().expect("config mutex");
            if base.revision > store.config_revision {
                return Err(SubmitError::Conflict {
                    field: "future self-target base".into(),
                });
            }
            if store.canonical_targets() {
                return Ok(TargetSource::Canonical);
            }
        }
        let paths = self
            .effect_paths
            .read()
            .expect("effect paths")
            .clone()
            .ok_or(SubmitError::Unavailable)?;
        Ok(
            if crate::maintenance::legacy_targets_absent(&paths.root)
                .map_err(|_| SubmitError::Unavailable)?
            {
                TargetSource::Fresh
            } else {
                TargetSource::Legacy
            },
        )
    }

    /// None hands off an untouched request to source-bound legacy import.
    pub(super) fn prepare_current_targets(
        &self,
        base: BaseRef,
        source: TargetSource,
        boot: bool,
    ) -> Result<Option<SaveResult>, SaveError> {
        let snapshot = self.snapshot();
        if snapshot.storage_fault.is_some() || snapshot.startup_error.is_some() {
            return Err(SaveError::StorageUnavailable);
        }
        let empty = CanonicalConfig::default();
        let current = snapshot.config.as_ref().unwrap_or(&empty);
        if !has_user_apps(current, APP_PACKAGE) {
            // A concurrent reset must win over the old preparation.
            if (source == TargetSource::Canonical && snapshot.config.is_none())
                || base.revision != snapshot.config_revision
            {
                return Err(SubmitError::Conflict {
                    field: "self-target base".into(),
                }
                .into());
            }
            if source == TargetSource::Legacy {
                return Ok(None);
            }
        }
        let mut next = with_self_target(current.clone(), APP_PACKAGE);
        if self.debug_lease_held() {
            next.debug = true;
        }
        if next == *current {
            return Ok(Some(SaveResult {
                revision: snapshot.config_revision,
                settings_changed: false,
                native: None,
                ports: None,
            }));
        }
        if !vpnhide_core_rpc::recovery::allows_save(&snapshot) {
            return Err(SubmitError::Busy.into());
        }
        config_edit::validate_candidate(&next)
            .map_err(|reason| SubmitError::Rejected { reason })?;
        let mut writes = config_edit::changed_app_paths(current, &next);
        let debug_changed = next.debug != current.debug;
        if debug_changed {
            writes.push(config_edit::toggle_path(
                vpnhide_core_rpc::ConfigToggle::Debug,
            ));
        }
        self.engine
            .store
            .lock()
            .expect("config mutex")
            .edits
            .check_paths(base, snapshot.config_revision, Some(&writes))?;
        let wait_for_startup = snapshot.runtime.native.selected().is_none();
        let cause = if boot || wait_for_startup || snapshot.maintenance_guard.blocks_runtime() {
            Reconcile::PersistOnly(&writes)
        } else {
            Reconcile::Save {
                writes: &writes,
                native_requested: debug_changed
                    || current.apps.get(APP_PACKAGE).map(|app| &app.native)
                        != next.apps.get(APP_PACKAGE).map(|app| &app.native),
            }
        };
        let result = self.reconcile(next, snapshot.config_revision, cause)?;
        if source == TargetSource::Fresh {
            // Creating just the managed role does not consume a late source.
            // Any subsequent edit or import moves past this revision.
            self.engine
                .store
                .lock()
                .expect("config mutex")
                .bootstrap_revision = Some(result.revision);
        }
        Ok(Some(result))
    }

    /// Only settings and local migration sources are needed here. Boot waits
    /// for the complete package inventory before selecting any recipient.
    pub fn prepare_boot_self_targets(&self) -> Result<Option<OperationId>, SubmitError> {
        if !self.diagnostics.configured() {
            return Ok(None);
        }
        let base = BaseRef {
            revision: self.config_revision(),
        };
        let source = self.target_source(base)?;
        let completed = self
            .call_writer(move |state| state.prepare_current_targets(base, source, true))?
            .map_err(|error| match error {
                SaveError::Refused(error) => error,
                SaveError::StorageUnavailable | SaveError::PersistenceUncertain => {
                    SubmitError::Unavailable
                }
            })?;
        if completed.is_some() {
            return Ok(None);
        }
        let op = self.issue_operation_id()?;
        let prepared = self.prepare_maintenance(op, &CoreCommand::ImportLegacyTargets { base })?;
        self.call_writer(move |state| state.execute_self_targets(op, base, prepared, true, None))??;
        let record = self
            .get_operation_record(op)
            .ok_or(SubmitError::Unavailable)?;
        if record.settled != Some(PhaseOutcome::Confirmed) {
            return Err(SubmitError::Unavailable);
        }
        Ok(Some(op))
    }

    pub(super) fn execute_self_targets(
        &self,
        op: OperationId,
        base: BaseRef,
        prepared: Option<crate::maintenance::PreparedMaintenance>,
        persist_only: bool,
        admitted: Option<crate::command_engine::AdmissionReply>,
    ) -> Result<Accepted, SubmitError> {
        let store = self.engine.store.lock().expect("config mutex").clone();
        if let Some(entry) = store.journal.get(op) {
            return if entry.base == base
                && entry.command == Some(journal::CommandIntent::PrepareSelfTargets)
            {
                Ok(Accepted { op })
            } else {
                Err(SubmitError::IdReused)
            };
        }
        // An ordinary setup may not use a durable entry just because the
        // caller preallocated an ID. A duplicate was handled above.
        let prepared = prepared
            .filter(|p| p.plan.has_legacy_targets())
            .ok_or_else(|| SubmitError::Rejected {
                reason: "ordinary_preparation_requires_reconcile".into(),
            })?;
        let current = store.config.clone().unwrap_or_default();
        let next = if store.canonical_targets() {
            with_self_target(current.clone(), APP_PACKAGE)
        } else {
            let candidate = &prepared.candidate;
            if !candidate.fully_interpreted() {
                return Err(SubmitError::Rejected {
                    reason: "self-target bootstrap requires complete legacy observations".into(),
                });
            }
            apply(&current, candidate, ImportMode::Merge, APP_PACKAGE)
        };
        // The APK may open while boot waits for package inventory. Preparing
        // its managed role must not start an independent activation path.
        let persist_only = persist_only
            || self
                .publisher
                .inspect(|s| s.runtime.native.selected().is_none());
        self.execute_durable(
            op,
            base,
            DurableAction::ImportLegacyTargets {
                config: next,
                persist_only,
            },
            Some(prepared.plan),
            admitted,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn state(root: &std::path::Path) -> Arc<CoreState> {
        let state = CoreState::load_with_journal(
            Publisher::new(7, Default::default()),
            root.join("config.json"),
            Some(root.join("journal.json")),
            None,
        )
        .unwrap();
        let legacy = root.join("legacy");
        fs::create_dir_all(legacy.join("data/adb/vpnhide_kmod")).unwrap();
        state.set_effect_paths(Some(crate::effects::EffectPaths { root: legacy }));
        state.configure_autonomous_diagnostics(root.join("app"));
        state
    }

    #[test]
    fn fresh_install_preparation_cannot_undo_a_later_reset() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path());
        let base = BaseRef { revision: 0 };
        let source = state.target_source(base).unwrap();
        let reset = state.issue_operation_id().unwrap();
        state.submit_command(reset, CoreCommand::FullReset).unwrap();
        assert!(matches!(
            state
                .call_writer(move |s| s.prepare_current_targets(base, source, true))
                .unwrap(),
            Err(SaveError::Refused(SubmitError::Conflict { .. }))
        ));
        assert!(!state.has_config());
        assert!(!root.path().join("config.json").exists());
        state.shutdown();
    }

    #[test]
    fn retained_legacy_sources_cannot_reactivate_the_last_removed_app() {
        use vpnhide_core_rpc::{AppConfig, ConfigAppField, SaveRequest};
        for existing_self in [true, false] {
            let root = tempfile::tempdir().unwrap();
            if existing_self {
                // Some 1.x releases created the managed role without importing 0.x.
                let config = with_self_target(CanonicalConfig::default(), APP_PACKAGE);
                fs::write(
                    root.path().join("config.json"),
                    crate::config_file::to_json_string(&config),
                )
                .unwrap();
            }
            let source = root.path().join("legacy/data/adb/vpnhide_kmod/targets.txt");
            let s = state(root.path());
            fs::write(&source, "com.old.app\n").unwrap();
            assert!(s.prepare_boot_self_targets().unwrap().is_some());
            assert!(
                s.snapshot().config.as_ref().unwrap().apps["com.old.app"]
                    .native
                    .enabled
            );
            s.save(SaveRequest {
                epoch: s.publisher.epoch(),
                base: BaseRef {
                    revision: s.config_revision(),
                },
                edit: ConfigEdit::App {
                    pkg: "com.old.app".into(),
                    field: ConfigAppField::Native,
                    value: AppConfig::default(),
                },
            })
            .unwrap();
            let expected = s.snapshot().config.clone().unwrap();
            assert!(!has_user_apps(&expected, APP_PACKAGE));
            assert_eq!(fs::read_to_string(source).unwrap(), "com.old.app\n");
            s.shutdown();
            let restored = state(root.path());
            assert_eq!(restored.prepare_boot_self_targets().unwrap(), None);
            assert_eq!(restored.snapshot().config, Some(expected));
            restored.shutdown();
        }
    }

    #[test]
    fn captured_legacy_cannot_resurrect_configuration_after_a_concurrent_reset() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path());
        fs::write(
            root.path().join("legacy/data/adb/vpnhide_kmod/targets.txt"),
            "com.old.app\n",
        )
        .unwrap();
        let base = BaseRef {
            revision: state.config_revision(),
        };
        let op = state.issue_operation_id().unwrap();
        let prepared = state
            .prepare_maintenance(op, &CoreCommand::ImportLegacyTargets { base })
            .unwrap();
        let reset = state.issue_operation_id().unwrap();
        state.submit_command(reset, CoreCommand::FullReset).unwrap();
        assert_eq!(
            state.get_operation_record(reset).unwrap().settled,
            Some(PhaseOutcome::Confirmed)
        );
        let result = state
            .call_writer(move |s| s.execute_self_targets(op, base, prepared, true, None))
            .unwrap();
        assert!(matches!(result, Err(SubmitError::Conflict { .. })));
        assert!(!state.has_config());
        assert!(!root.path().join("config.json").exists());
        state.shutdown();
    }

    #[test]
    fn a_future_base_is_refused_before_preparing_legacy_sources() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path());
        let op = state.issue_operation_id().unwrap();
        let future = BaseRef {
            revision: state.config_revision() + 1,
        };
        assert!(matches!(
            state.prepare_maintenance(op, &CoreCommand::ImportLegacyTargets { base: future }),
            Err(SubmitError::Conflict { .. })
        ));
        assert!(state.get_operation_record(op).is_none());
        assert!(!state.has_config());
        state.shutdown();
    }

    #[test]
    fn captured_bootstrap_yields_to_fresh_configured_user_choices() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path());
        state.prepare_boot_self_targets().unwrap();
        fs::write(
            root.path().join("legacy/data/adb/vpnhide_kmod/targets.txt"),
            "com.old.app\n",
        )
        .unwrap();
        let base = BaseRef {
            revision: state.config_revision(),
        };
        let op = state.issue_operation_id().unwrap();
        let prepared = state
            .prepare_maintenance(op, &CoreCommand::ImportLegacyTargets { base })
            .unwrap();
        state
            .save(vpnhide_core_rpc::SaveRequest {
                epoch: state.publisher.epoch(),
                base,
                edit: ConfigEdit::App {
                    pkg: "com.fresh.app".into(),
                    field: vpnhide_core_rpc::ConfigAppField::Java,
                    value: vpnhide_core_rpc::AppConfig {
                        java: true,
                        ..Default::default()
                    },
                },
            })
            .unwrap();
        state
            .call_writer(move |s| s.execute_self_targets(op, base, prepared, true, None))
            .unwrap()
            .unwrap();
        let config = state.snapshot().config.unwrap();
        assert!(config.apps["com.fresh.app"].java);
        assert!(!config.apps.contains_key("com.old.app"));
        state.shutdown();
    }
}
