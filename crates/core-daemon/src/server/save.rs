//! Ordinary field edits. A save has one caller and one direct reply. The
//! canonical rename is its only commit point. Recovery reads the file afresh.
use super::*;
use crate::operation::PhaseRunner;
use vpnhide_core_rpc::{
    ApplyResult, NativeBackend, PortsResult, SaveError, SaveRequest, SaveResult, StateSnapshot,
};

struct PolicyChanges {
    native: bool,
    ports: bool,
}

impl PolicyChanges {
    fn between(before: &CanonicalConfig, after: &CanonicalConfig) -> Self {
        fn native(
            c: &CanonicalConfig,
        ) -> impl Iterator<Item = (&String, &vpnhide_core_rpc::NativeRole)> {
            c.apps
                .iter()
                .filter(|(_, a)| a.native.enabled)
                .map(|(name, a)| (name, &a.native))
        }
        fn ports(
            c: &CanonicalConfig,
        ) -> impl Iterator<Item = (&String, &Option<vpnhide_core_rpc::PortPolicy>)> {
            c.apps
                .iter()
                .filter(|(_, a)| a.ports)
                .map(|(name, a)| (name, &a.port_policy))
        }
        Self {
            native: before.debug != after.debug
                || before.settings.optional_features != after.settings.optional_features
                || !native(before).eq(native(after)),
            ports: !ports(before).eq(ports(after)),
        }
    }

    fn publish(&self, snapshot: &mut StateSnapshot, next: CanonicalConfig, revision: u64) {
        let previous = snapshot.config_revision;
        snapshot.config = Some(next);
        snapshot.config_revision = revision;
        // Preserve the existing wire view only for a policy that did not change.
        snapshot.apply_evidence.retain_mut(|e| {
            let changed = match e.phase {
                ConfigPhase::Native => self.native,
                ConfigPhase::Ports => self.ports,
                _ => return true,
            };
            if changed {
                return false;
            }
            if e.desired_revision == previous {
                e.desired_revision = revision;
            }
            true
        });
        if self.ports {
            CoreState::publish_phase(snapshot, None, ConfigPhase::Ports, PhaseOutcome::Running);
        }
        if self.native {
            CoreState::publish_phase(snapshot, None, ConfigPhase::Native, PhaseOutcome::Running);
            snapshot.native_view.delivery = None;
            snapshot.backend.applied = None;
        } else if let Some(delivery) = &mut snapshot.native_view.delivery
            && delivery.config_revision == previous
        {
            delivery.config_revision = revision;
        }
    }
}

impl CoreState {
    pub fn save(&self, request: SaveRequest) -> Result<SaveResult, SaveError> {
        self.call_writer(move |state| state.save_fields(request))?
    }

    pub(super) fn save_fields(&self, request: SaveRequest) -> Result<SaveResult, SaveError> {
        let SaveRequest { epoch, base, edit } = request;
        if epoch != self.publisher.epoch() {
            return Err(SubmitError::Conflict {
                field: "worker epoch".into(),
            }
            .into());
        }
        config_edit::validate_edit(&edit).map_err(|reason| SubmitError::Rejected { reason })?;
        if matches!(
            edit,
            ConfigEdit::Replace { .. } | ConfigEdit::RepairActivation
        ) {
            return Err(SubmitError::Rejected {
                reason: "field edits only".into(),
            }
            .into());
        }
        let snapshot = self.snapshot();
        if snapshot.storage_fault.is_some() || snapshot.startup_error.is_some() {
            return Err(SaveError::StorageUnavailable);
        }
        if !vpnhide_core_rpc::recovery::allows_save(&snapshot) {
            return Err(SubmitError::Busy.into());
        }
        let (current, mut revision) = {
            let store = self.engine.store.lock().expect("config mutex");
            if base.revision < store.journal.conflict_floor {
                return Err(SubmitError::Conflict {
                    field: "config".into(),
                }
                .into());
            }
            if let Some(field) = config_edit::conflict_field(
                base.revision,
                store.config_revision,
                &edit,
                &store.field_revisions,
            ) {
                return Err(SubmitError::Conflict { field }.into());
            }
            (
                store.config.clone().ok_or(SubmitError::Unavailable)?,
                store.config_revision,
            )
        };
        let mut next = apply_canonical_edit(&current, &edit);
        if self.debug_lease_held() {
            next.debug = true;
        }
        config_edit::validate_candidate(&next)
            .map_err(|reason| SubmitError::Rejected { reason })?;
        let changes = PolicyChanges::between(&current, &next);
        let native_wire = if changes.native && self.native_enabled() {
            self.admit_native_capacity(&next)?
        } else {
            None
        };
        let ticket = self.dispatch_fence.fetch_add(1, Ordering::SeqCst) + 1;
        if current != next {
            revision = revision
                .checked_add(1)
                .ok_or(SaveError::StorageUnavailable)?;
            self.persist_settings(&next)?;
            let mut store = self.engine.store.lock().expect("config mutex");
            store.config = Some(next.clone());
            store.config_revision = revision;
            // A later specialized command may persist its own revision floor.
            // Save itself never serializes the journal or per-field history.
            store.journal.config_revision = revision;
            config_edit::note_writes(
                &mut store.field_revisions,
                &config_edit::write_set(&edit),
                revision,
            );
            // Keep conflict protection bounded even if packages churn for months.
            if store.field_revisions.len() > vpnhide_core_rpc::MAX_BATCH_EDITS {
                store.journal.conflict_floor = revision;
                store.field_revisions.clear();
            }
            self.publisher
                .update(|s| changes.publish(s, next.clone(), revision));
        }
        crate::recovery::maybe_delay_for_test("save-delivery");
        let mut runner =
            RealPhaseRunner::new_with_ports(None, self.kmod_ctl_path.clone(), self.ports_enabled());
        runner.native = self.native_handle();
        runner.native_wire = native_wire;
        let ports = if changes.ports {
            self.reconcile_ports(&runner, &next, ticket)
        } else {
            PortsResult::both(ApplyResult::Unchanged)
        };
        let native = if changes.native {
            self.reconcile_native(&runner, &next, ticket, revision)
        } else {
            ApplyResult::Unchanged
        };
        // A missing recipient can end reconciliation before any runner started.
        self.publisher.update_if_changed(|s| {
            let mut changed = false;
            for evidence in &mut s.apply_evidence {
                if evidence.op.is_some() || evidence.outcome != PhaseOutcome::Running {
                    continue;
                }
                let result = match evidence.phase {
                    ConfigPhase::Native => native,
                    ConfigPhase::Ports => ports.overall(),
                    _ => continue,
                };
                if let Some(outcome) = result.phase() {
                    evidence.outcome = outcome;
                    changed = true;
                }
            }
            changed
        });
        Ok(SaveResult {
            revision,
            native,
            ports,
        })
    }

    fn persist_settings(&self, candidate: &CanonicalConfig) -> Result<(), SaveError> {
        let path = self
            .config_path
            .as_deref()
            .ok_or(SaveError::StorageUnavailable)?;
        crate::recovery::maybe_crash_for_test("save-before-write");
        let runner = RealPhaseRunner::new(Some(path.to_owned()), None);
        match runner.run(ConfigPhase::Persist, candidate) {
            PhaseOutcome::Confirmed => {}
            PhaseOutcome::Unknown => {
                if config_file::read(path).ok().flatten().as_ref() != Some(candidate)
                    || config_file::sync_after_rename(
                        path.parent().unwrap_or_else(|| std::path::Path::new(".")),
                    )
                    .is_err()
                {
                    self.publisher.update(|s| {
                        s.storage_fault = Some("canonical write durability unconfirmed".into());
                        s.mutation_held = true;
                    });
                    return Err(SaveError::PersistenceUncertain);
                }
            }
            _ => return Err(SaveError::StorageUnavailable),
        }
        crate::recovery::maybe_crash_for_test("save-after-rename");
        Ok(())
    }

    fn reconcile_native(
        &self,
        runner: &RealPhaseRunner,
        next: &CanonicalConfig,
        ticket: u64,
        revision: u64,
    ) -> ApplyResult {
        let snapshot = self.snapshot();
        if !self.native_enabled()
            || snapshot.backend.runtime_conflict
            || snapshot.maintenance_guard.blocks_runtime()
            || snapshot.held_resources.iter().any(|p| {
                matches!(
                    p,
                    ConfigPhase::Native | ConfigPhase::Secret | ConfigPhase::Maintenance
                )
            })
            || self.dispatch_fence.load(Ordering::SeqCst) != ticket
        {
            return ApplyResult::Unavailable;
        }
        let Some(backend) = runner
            .native
            .as_ref()
            .and_then(|n| n.lock().expect("native boot").selected())
        else {
            return ApplyResult::Unavailable;
        };
        if backend == NativeBackend::Zygisk {
            // Grant publication still needs its own durable generation and recovery.
            // It cannot share the ordinary kernel apply path.
            let Ok(op) = self.issue_operation_id_direct() else {
                return ApplyResult::Unknown;
            };
            if self
                .execute_edit_opts(
                    op,
                    BaseRef { revision },
                    &ConfigEdit::RepairActivation,
                    SubmitOptions {
                        plan: Some(PlanKind::NativeOnly),
                        automatic_repair: true,
                        ..Default::default()
                    },
                    CommandSpec::default(),
                )
                .is_err()
            {
                return ApplyResult::Unknown;
            }
            return match self.get_operation_record(op).and_then(|r| r.settled) {
                Some(PhaseOutcome::Confirmed) => ApplyResult::Applied,
                Some(PhaseOutcome::FailedKnown) => ApplyResult::Failed,
                _ => ApplyResult::Unknown,
            };
        }
        let Some((owner, wire)) = &runner.native_wire else {
            return ApplyResult::Unavailable;
        };
        if *owner != backend {
            return ApplyResult::Unavailable;
        }
        let outcome = runner.run(ConfigPhase::Native, next);
        self.publisher.update(|s| {
            crate::native_status::publish_delivery(
                &mut s.native_view,
                None,
                revision,
                outcome,
                Some((backend, wire)),
            );
            Self::publish_phase(s, None, ConfigPhase::Native, outcome);
        });
        self.publish_native_boot((outcome == PhaseOutcome::Confirmed).then_some(backend));
        match outcome {
            PhaseOutcome::Confirmed => ApplyResult::Applied,
            PhaseOutcome::FailedKnown => ApplyResult::Failed,
            _ => ApplyResult::Unknown,
        }
    }

    fn reconcile_ports(
        &self,
        runner: &RealPhaseRunner,
        next: &CanonicalConfig,
        ticket: u64,
    ) -> PortsResult {
        if !self.ports_enabled()
            || self.snapshot().held_resources.contains(&ConfigPhase::Ports)
            || self.dispatch_fence.load(Ordering::SeqCst) != ticket
        {
            return PortsResult::both(ApplyResult::Unavailable);
        }
        let outcome = runner.run(ConfigPhase::Ports, next);
        self.publisher
            .update(|s| Self::publish_phase(s, None, ConfigPhase::Ports, outcome));
        self.publish_native_boot(None);
        match runner.take_ports_report() {
            Some(report) => PortsResult {
                ipv4: report.ipv4.into(),
                ipv6: report.ipv6.into(),
            },
            None => PortsResult::both(ApplyResult::Unknown),
        }
    }
}
