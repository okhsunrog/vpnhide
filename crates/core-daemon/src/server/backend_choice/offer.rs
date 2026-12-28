//! Upgrade offer is a retained Core fact, never a diagnostic fallback or effect.
use super::*;
use crate::maintenance::legacy_modules::Standalone;
use crate::payloads::selection;
use vpnhide_core_rpc::{BackendChoice, BackendMigrationOffer, NativeBackend};

pub(crate) fn valid_offer(journal: &Journal) -> bool {
    for entry in &journal.operations {
        if let Some(journal::CommandIntent::AcknowledgeBackendOffer { source_commit, .. }) =
            &entry.command
            && (journal.version < 20
                || source_commit.len() != 40
                || !source_commit
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                || entry.record.settled != Some(PhaseOutcome::Confirmed)
                || entry.record.phases.len() != 1
                || entry.record.phases[0].phase != ConfigPhase::Maintenance
                || entry.record.phases[0].outcome != PhaseOutcome::Confirmed
                || entry.candidate.is_some()
                || entry.native_intent.is_some()
                || entry.admission.as_ref().is_none_or(|admission| {
                    admission.from_revision != entry.base.revision
                        || admission.commit_revision != entry.base.revision
                        || !admission.writes.is_empty()
                }))
        {
            return false;
        }
    }
    let Some(offer) = &journal.backend_offer else {
        return true;
    };
    if journal.version < 20
        || offer.source_commit.len() != 40
        || !offer
            .source_commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !matches!(offer.target, BackendChoice::Fixed { .. })
        || (offer.kept && !offer.displayed)
    {
        return false;
    }
    offer.operation.is_none_or(|operation| {
        journal.get(operation).is_some_and(|entry| {
            entry.record.settled == Some(PhaseOutcome::Confirmed)
                && entry.command
                    == Some(journal::CommandIntent::AcknowledgeBackendOffer {
                        source_commit: offer.source_commit.clone(),
                        keep: offer.kept,
                    })
        })
    })
}
impl CoreState {
    /// Only the installed, running Core can replace independent 1.x modules.
    /// A failed/aborted ZIP installation never gets here. Reuse the ordinary
    /// choice writer, including its boot boundary and exact retirement proof.
    pub(crate) fn prepare_standalone_migration(&self) -> Result<(), String> {
        let Some(boot) = self.native_context() else {
            return Ok(());
        };
        if boot.selected().is_some()
            || !boot
                .env
                .modules
                .as_deref()
                .is_some_and(LegacyInventory::present)
            || self.storage_unavailable()
        {
            return Ok(());
        }
        let store = self.engine.store.lock().expect("config mutex").clone();
        let journal = &store.journal;
        if journal.backend_choice.is_some()
            || journal.has_unknown()
            || journal.zygisk_projection.is_some()
            || journal.zygisk_withdrawal.is_some()
            || journal.replacement.as_ref().is_some_and(|r| r.retained())
        {
            return Ok(());
        }
        let paths = self.projection_paths().map_err(|e| format!("{e:?}"))?;
        let change = PreparedSwitch::prepare(paths, false).map_err(|e| e.to_string())?;
        let (root, inventory) = change.legacy_context().ok_or("no standalone modules")?;
        let setup = inventory
            .standalone()
            .ok_or("ambiguous standalone installation")?;
        let packages = vpnhide_activator::PackageUidMap::from_pm_before(
            std::time::Instant::now() + vpnhide_core_rpc::CALL_DEADLINE,
            || false,
        )
        .map_err(|e| e.to_string())?;
        let config = store.config.as_ref().ok_or("no migrated configuration")?;
        let preview = crate::native_boot::prepared::preview_projection_adoption_choice(
            &boot.env, config, &packages, root, inventory,
        )
        .map_err(|e| e.reason)?;
        let enabled =
            matches!(setup, Standalone::Native(backend) if boot.env.standalone_enabled(backend));
        let plan = standalone_plan(
            setup,
            enabled,
            preview.ownership,
            &preview.assessment.candidates,
        )?;
        match plan {
            Migration::Offer(target) => {
                let source = preview.binding.source_commit.clone();
                self.save_backend_offer(store, boot.env, preview, source, target)
            }
            Migration::Stage(choice) => {
                let request = BackendChoiceRequest {
                    expected_revision: 0,
                    choice,
                    acknowledged_warning: None,
                };
                let base = BaseRef {
                    revision: store.config_revision,
                };
                let prepared = PreparedBackendChoice {
                    directory: Some(change),
                    preview,
                    config: config.clone(),
                    bootstrap_resolution: None,
                    publication: None,
                    withdrawal: None,
                };
                prepared.check(&request).map_err(|e| format!("{e:?}"))?;
                let op = self.issue_operation_id().map_err(|e| format!("{e:?}"))?;
                self.call_writer(move |state| {
                    state.execute_backend_choice(op, base, request, None, Some(prepared))
                })
                .and_then(|r| r)
                .map(|_| ())
                .map_err(|e| format!("{e:?}"))
            }
        }
    }

    pub(crate) fn prepare_backend_offer(&self) -> Result<(), String> {
        if self.snapshot().startup_error.is_some() || self.snapshot().storage_fault.is_some() {
            return Ok(());
        }
        let store = self.engine.store.lock().expect("config mutex").clone();
        if store.journal.has_unknown()
            || store
                .journal
                .zygisk_withdrawal
                .as_ref()
                .is_some_and(|work| work.retained())
        {
            return Ok(());
        }
        let Some(source_commit) = upgrade_source(&store.journal) else {
            return Ok(());
        };
        if store
            .journal
            .backend_offer
            .as_ref()
            .is_some_and(|offer| offer.source_commit == source_commit)
        {
            return Ok(());
        }
        let config = store
            .config
            .as_ref()
            .ok_or("migration offer needs current config")?;
        let Some(boot) = self.native_context() else {
            return Ok(());
        };
        if boot.selected() != Some(NativeBackend::Zygisk) {
            return Ok(());
        }
        let env = boot.env;
        let current_boot = crate::native_boot::read_boot_id(&env.boot_id_path);
        let Some(authority) = &store.journal.zygisk_authority else {
            return Ok(());
        };
        if authority
            .reference()
            .is_none_or(|reference| reference.boot_id != current_boot)
        {
            return Ok(());
        }
        if !store
            .journal
            .get(authority.operation)
            .is_some_and(|entry| entry.matches_grant(authority, config))
        {
            return Ok(());
        }
        let recipient = authority
            .intent
            .zygisk_module
            .as_ref()
            .ok_or("migration offer recipient missing")?;
        crate::zygisk::ZygiskTarget::open(recipient)?.require_authorization(authority)?;
        let packages = vpnhide_activator::PackageUidMap::from_pm_before(
            std::time::Instant::now() + std::time::Duration::from_secs(5),
            || false,
        )
        .map_err(|e| e.to_string())?;
        let preview = crate::native_boot::prepared::preview_choice(&env, config, &packages)
            .map_err(|e| e.reason)?;
        let target =
            selection::preferred(&preview.assessment.candidates, BackendChoice::Auto, None);
        let Some(backend) = target else {
            return Ok(());
        };
        self.save_backend_offer(store, env, preview, source_commit, backend)
    }

    fn save_backend_offer(
        &self,
        store: ConfigStore,
        env: crate::native_boot::NativeEnv,
        preview: ChoicePreview,
        source_commit: String,
        backend: NativeBackend,
    ) -> Result<(), String> {
        self.call_writer(move |state| {
            let mut current = state.engine.store.lock().expect("config mutex").clone();
            if current.config != store.config
                || current.config_revision != store.config_revision
                || current.journal.replacement != store.journal.replacement
                || current.journal.zygisk_projection != store.journal.zygisk_projection
                || current.journal.zygisk_withdrawal != store.journal.zygisk_withdrawal
                || current.journal.zygisk_authority != store.journal.zygisk_authority
                || current.journal.backend_choice != store.journal.backend_choice
                || current.journal.has_unknown()
                || current
                    .journal
                    .backend_offer
                    .as_ref()
                    .is_some_and(|offer| offer.source_commit == source_commit)
            {
                return Ok(());
            }
            crate::native_boot::prepared::validate_bundle_binding(Some(&preview.binding))?;
            if crate::native_boot::read_boot_id(&env.boot_id_path) != preview.boot_id {
                return Err("migration offer boot changed".into());
            }
            current.journal.backend_offer = Some(BackendMigrationOffer {
                source_commit,
                target: BackendChoice::Fixed { backend },
                displayed: false,
                kept: false,
                operation: None,
            });
            let path = state
                .journal_path
                .as_ref()
                .ok_or("migration offer needs durable journal")?;
            journal::write_atomic(path, &current.journal).map_err(|e| e.to_string())?;
            *state.engine.store.lock().expect("config mutex") = current.clone();
            state.publish_store(&current);
            Ok(())
        })
        .map_err(|e| format!("migration offer writer unavailable: {e:?}"))?
    }

    pub(crate) fn acknowledge_backend_offer(
        &self,
        op: OperationId,
        base: BaseRef,
        source_commit: String,
        keep: bool,
    ) -> Result<Accepted, SubmitError> {
        let mut store = self.engine.store.lock().expect("config mutex").clone();
        let intent = journal::CommandIntent::AcknowledgeBackendOffer {
            source_commit: source_commit.clone(),
            keep,
        };
        if let Some(entry) = store.journal.get(op) {
            return if entry.command.as_ref() == Some(&intent) && entry.base == base {
                Ok(Accepted { op })
            } else {
                Err(SubmitError::IdReused)
            };
        }
        if self.snapshot().startup_error.is_some() || self.snapshot().storage_fault.is_some() {
            return Err(SubmitError::Unavailable);
        }
        if store.journal.is_retired(op) {
            return Err(SubmitError::Expired);
        }
        if op.0 == 0 || op.0 > store.journal.issued_through {
            return Err(SubmitError::Rejected {
                reason: "operation_not_allocated".into(),
            });
        }
        if base.revision > store.config_revision {
            return Err(SubmitError::Conflict {
                field: "backend_offer_config_base".into(),
            });
        }
        let offer = store
            .journal
            .backend_offer
            .as_mut()
            .filter(|offer| offer.source_commit == source_commit)
            .ok_or(SubmitError::Rejected {
                reason: "backend_offer_not_current".into(),
            })?;
        if offer.kept && !keep {
            return Err(SubmitError::Rejected {
                reason: "backend_offer_already_kept".into(),
            });
        }
        offer.displayed = true;
        offer.kept |= keep;
        offer.operation = Some(op);
        store.journal.upsert(JournalEntry {
            admission: Some(journal::Admission {
                from_revision: base.revision,
                commit_revision: base.revision,
                writes: vec![],
            }),
            command: Some(intent),
            maintenance: None,
            maintenance_report: None,
            superseded_by: None,
            superseded_phases: vec![],
            finalized_unknown: false,
            base,
            legacy_edit: None,
            candidate: None,
            native_intent: None,
            record: OperationRecord {
                op,
                phases: vec![PhaseRecord {
                    phase: ConfigPhase::Maintenance,
                    outcome: PhaseOutcome::Confirmed,
                }],
                settled: Some(PhaseOutcome::Confirmed),
                ports: None,
            },
        });
        let mut reply = None;
        let mut accepted = false;
        let mut previous = self.engine.store.lock().expect("config mutex").clone();
        self.persist_choice_store(&mut previous, store, op, &mut reply, &mut accepted)
            .map_err(|_| SubmitError::Unavailable)?;
        Ok(Accepted { op })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Migration {
    Stage(BackendChoice),
    Offer(NativeBackend),
}

fn standalone_plan(
    setup: Standalone,
    enabled: bool,
    ownership: Ownership,
    candidates: &[selection::Candidate],
) -> Result<Migration, String> {
    use NativeBackend::*;
    let eligible = |backend| {
        selection::preferred(candidates, BackendChoice::Fixed { backend }, None).is_some()
    };
    match ownership {
        Ownership::Unknown | Ownership::Foreign => return Err("unresolved Native owner".into()),
        Ownership::Resident(Builtin) if eligible(Builtin) => {
            return Ok(Migration::Stage(BackendChoice::Auto));
        }
        Ownership::Resident(family) if setup != Standalone::Native(family) => {
            return Err("unexpected live backend".into());
        }
        _ => {}
    }
    let kernel = selection::preferred(candidates, BackendChoice::Auto, None);
    if setup == Standalone::Native(Zygisk) && enabled {
        return kernel
            .or_else(|| eligible(Zygisk).then_some(Zygisk))
            .map(Migration::Offer)
            .ok_or("no compatible migration target".into());
    }
    if kernel.is_none() {
        return Err("no compatible kernel replacement".into());
    }
    // Preserve a deliberate 1.x KPM installation even if Auto would pick kmod.
    if setup == Standalone::Native(Kpm) && enabled && eligible(Kpm) && kernel != Some(Builtin) {
        return Ok(Migration::Stage(BackendChoice::Fixed { backend: Kpm }));
    }
    Ok(Migration::Stage(BackendChoice::Auto))
}

pub(crate) fn upgrade_source(journal: &Journal) -> Option<String> {
    let published = journal.zygisk_projection.as_ref()?;
    if let Some(replacement) = &journal.replacement {
        return (replacement.status.stage == vpnhide_core_rpc::CoreMaintenanceStage::Verified
            && replacement.projection.is_some()
            && published.descriptor.source_commit != replacement.request.expected_commit)
            .then(|| replacement.request.expected_commit.clone());
    }
    let origin = published.install_continuity.as_ref()?;
    let old = crate::payloads::Manifest::parse(origin.intent.previous_manifest.as_bytes()).ok()?;
    (origin.valid(published) && old.bundle_commit != published.descriptor.source_commit)
        .then(|| published.descriptor.source_commit.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_core_rpc::{CoreCommand, StateSnapshot};

    #[test]
    fn active_standalone_zygisk_needs_a_choice_even_with_ports_and_a_usable_kernel() {
        use NativeBackend::*;
        let plan = |enabled, owner, available: &[NativeBackend]| {
            let candidates = available
                .iter()
                .map(|&backend| selection::Candidate {
                    backend,
                    payload_indices: vec![],
                    eligibility: Ok(()),
                })
                .collect::<Vec<_>>();
            standalone_plan(Standalone::Native(Zygisk), enabled, owner, &candidates)
        };
        assert_eq!(
            plan(true, Ownership::Clear, &[Kpm, Kmod, Zygisk]),
            Ok(Migration::Offer(Kmod))
        );
        assert_eq!(
            plan(true, Ownership::Clear, &[Zygisk, Kpm]),
            Ok(Migration::Offer(Kpm))
        );
        assert_eq!(
            plan(true, Ownership::Clear, &[Zygisk]),
            Ok(Migration::Offer(Zygisk))
        );
        assert_eq!(
            plan(false, Ownership::Clear, &[Kmod, Zygisk]),
            Ok(Migration::Stage(BackendChoice::Auto))
        );
        assert_eq!(
            plan(true, Ownership::Resident(Builtin), &[Builtin, Kmod, Zygisk]),
            Ok(Migration::Stage(BackendChoice::Auto))
        );
        assert!(plan(true, Ownership::Resident(Kpm), &[Kpm]).is_err());
        assert!(plan(true, Ownership::Unknown, &[Kmod, Zygisk]).is_err());
        assert!(plan(true, Ownership::Clear, &[]).is_err());
    }

    #[test]
    fn ordinary_upgrade_keeps_a_working_kpm_and_never_enables_injection_by_itself() {
        use NativeBackend::*;
        let candidates = [Kmod, Kpm, Zygisk].map(|backend| selection::Candidate {
            backend,
            payload_indices: vec![],
            eligibility: Ok(()),
        });
        let kpm = Standalone::Native(Kpm);
        assert_eq!(
            standalone_plan(kpm, true, Ownership::Resident(Kpm), &candidates),
            Ok(Migration::Stage(BackendChoice::Fixed { backend: Kpm }))
        );
        for (setup, owner) in [
            (Standalone::Ports, Ownership::Clear),
            (Standalone::Native(Kmod), Ownership::Resident(Kmod)),
        ] {
            assert_eq!(
                standalone_plan(setup, true, owner, &candidates),
                Ok(Migration::Stage(BackendChoice::Auto))
            );
            assert!(standalone_plan(setup, true, owner, &candidates[2..]).is_err());
        }
    }
    fn fixture() -> (tempfile::TempDir, Arc<CoreState>) {
        let root = tempfile::tempdir().unwrap();
        let state = CoreState::load_with_journal(
            Publisher::new(1, StateSnapshot::default()),
            root.path().join("config.json"),
            Some(root.path().join("journal.json")),
            None,
        )
        .unwrap();
        let path = root.path().join("journal.json");
        state
            .call_writer(move |state| {
                let mut store = state.engine.store.lock().unwrap().clone();
                store.journal.backend_offer = Some(BackendMigrationOffer {
                    source_commit: "a".repeat(40),
                    target: BackendChoice::Fixed {
                        backend: NativeBackend::Kmod,
                    },
                    displayed: false,
                    kept: false,
                    operation: None,
                });
                journal::write_atomic(&path, &store.journal).unwrap();
                *state.engine.store.lock().unwrap() = store.clone();
                state.publish_store(&store);
            })
            .unwrap();
        (root, state)
    }
    #[test]
    fn offer_display_and_keep_are_atomic_idempotent_and_never_backend_commands() {
        let (root, state) = fixture();
        for keep in [false, true] {
            let op = state.issue_operation_id().unwrap();
            let command = CoreCommand::AcknowledgeBackendOffer {
                base: BaseRef { revision: 0 },
                source_commit: "a".repeat(40),
                keep,
            };
            state.submit_command(op, command.clone()).unwrap();
            state.submit_command(op, command).unwrap();
            let mut saved = journal::read(&root.path().join("journal.json")).unwrap();
            saved.retain_settled = 0;
            saved.prune();
            assert!(saved.get(op).is_some());
            let offer = saved.backend_offer.as_ref().unwrap();
            assert!(offer.displayed);
            assert_eq!(offer.kept, keep);
            assert_eq!(offer.operation, Some(op));
            assert!(saved.backend_choice.is_none());
            assert!(saved.zygisk_projection.is_none());
            assert!(saved.zygisk_authority.is_none());
            assert!(!root.path().join("config.json").exists());
            assert!(!root.path().join("data/adb/dispatch-count").exists());
            saved.version = 19;
            let invalid = root.path().join("old-schema.json");
            journal::write_atomic(&invalid, &saved).unwrap();
            assert!(journal::read(&invalid).is_err());
        }
        let old = state.issue_operation_id().unwrap();
        assert!(
            state
                .submit_command(
                    old,
                    CoreCommand::AcknowledgeBackendOffer {
                        base: BaseRef { revision: 0 },
                        source_commit: "b".repeat(40),
                        keep: false
                    }
                )
                .is_err()
        );
        assert!(state.get_operation_record(old).is_none());
        state.shutdown();
        let restored = CoreState::load_with_journal(
            Publisher::new(2, StateSnapshot::default()),
            root.path().join("config.json"),
            Some(root.path().join("journal.json")),
            None,
        )
        .unwrap();
        assert!(
            restored
                .engine
                .store
                .lock()
                .unwrap()
                .journal
                .backend_offer
                .as_ref()
                .unwrap()
                .kept
        );
        restored.shutdown();
    }
    #[test]
    fn lost_offer_ack_write_is_recovered_without_replaying_a_backend_effect() {
        for after in [false, true] {
            let (root, state) = fixture();
            let op = state.issue_operation_id().unwrap();
            let later = state.issue_operation_id().unwrap();
            state
                .call_writer(move |state| {
                    journal::fail_write(1, after);
                    assert!(
                        state
                            .acknowledge_backend_offer(
                                op,
                                BaseRef { revision: 0 },
                                "a".repeat(40),
                                false
                            )
                            .is_err()
                    );
                })
                .unwrap();
            let saved = journal::read(&root.path().join("journal.json")).unwrap();
            assert_eq!(saved.backend_offer.as_ref().unwrap().displayed, after);
            assert_eq!(saved.get(op).is_some(), after);
            let before = std::fs::read(root.path().join("journal.json")).unwrap();
            assert_eq!(
                state.submit_command(
                    later,
                    CoreCommand::AcknowledgeBackendOffer {
                        base: BaseRef { revision: 0 },
                        source_commit: "a".repeat(40),
                        keep: true
                    }
                ),
                Err(SubmitError::Unavailable)
            );
            assert_eq!(
                std::fs::read(root.path().join("journal.json")).unwrap(),
                before
            );
            assert!(saved.backend_choice.is_none());
            assert!(saved.zygisk_authority.is_none());
            state.shutdown();
        }
    }
}
