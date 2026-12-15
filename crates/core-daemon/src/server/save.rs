//! Ordinary field edits. A save has one caller and one direct reply. The
//! canonical rename is its only commit point. Recovery reads the file afresh.
use super::*;
use crate::operation::PhaseRunner;
use crate::runtime::PortsProjection;
use vpnhide_core_rpc::{
    ApplyError, ApplyState, ConfigAppField, ConfigSetField, ConfigToggle, NativeBackend,
    NativePolicyId, PortsRuntime, SaveError, SaveRequest, SaveResult,
};

fn touches_native(edit: &ConfigEdit, current: &CanonicalConfig) -> bool {
    match edit {
        ConfigEdit::Batch { edits } => edits.iter().any(|e| touches_native(e, current)),
        ConfigEdit::RemoveApp { pkg } => current.apps.get(pkg).is_some_and(|a| a.native.enabled),
        ConfigEdit::Toggle {
            field: ConfigToggle::Debug | ConfigToggle::Filesystem,
            ..
        }
        | ConfigEdit::SettingSet {
            field: ConfigSetField::OptionalFeatures,
            ..
        }
        | ConfigEdit::App {
            field: ConfigAppField::Native,
            ..
        } => true,
        _ => false,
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
        let (current, revision) = {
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
        let changed = current != next;
        self.reconcile(next, changed.then_some(&edit), revision, None)
    }

    pub(crate) fn reconcile_observation(
        &self,
        before: vpnhide_core_rpc::StateSnapshot,
        mut changes: crate::runtime::Changes,
    ) -> Result<(), SaveError> {
        use vpnhide_core_rpc::ObservationFreshness;
        let observed = &before.backend;
        let active = observed.selected.filter(|b| *b != NativeBackend::Zygisk);
        let live = active.is_some()
            && observed.observed_freshness == ObservationFreshness::Current
            && observed.active == active
            && !observed.runtime_conflict;
        let policy = before.runtime.native.policy;
        if let ApplyState::Applied(id) | ApplyState::RestartRequired { policy: id, .. } = policy
            && Some(id.backend) == active
        {
            let replaced = matches!(id.backend, NativeBackend::Kmod | NativeBackend::Builtin)
                && self
                    .kmod_ctl_path
                    .as_deref()
                    .and_then(crate::runtime::identity)
                    != id.receiver;
            changes.native = replaced
                || observed.runtime_conflict
                || (observed.observed_freshness == ObservationFreshness::Current && !live);
        }
        let returned = live && policy == ApplyState::Unavailable(ApplyError::ReceiverChanged);
        if !returned && changes == crate::runtime::Changes::default() {
            return Ok(());
        }
        self.call_writer(move |state| {
            let current = state.snapshot();
            // Reject samples from an obsolete policy or receiver.
            if current.runtime != before.runtime
                || current.config_revision != before.config_revision
                || current.backend != before.backend
                || current.runtime.applying()
                || !current.operations_in_flight.is_empty()
                || current.config.is_none()
            {
                return Err(SaveError::Refused(SubmitError::Busy));
            }
            if changes.native || changes.ipv4 || changes.ipv6 {
                state.publisher.update(|s| {
                    if changes.native {
                        s.runtime.native.policy =
                            ApplyState::Unavailable(ApplyError::ReceiverChanged);
                        s.native_view.delivery = None;
                        s.backend.applied = None;
                    }
                    if changes.ipv4 {
                        s.runtime.ports.ipv4 = ApplyState::Unavailable(ApplyError::RulesLost);
                    }
                    if changes.ipv6 {
                        s.runtime.ports.ipv6 = ApplyState::Unavailable(ApplyError::RulesLost);
                    }
                });
            }
            if !vpnhide_core_rpc::recovery::allows_save(&current) {
                return Err(SaveError::Refused(SubmitError::Busy));
            }
            if !changes.packages && !returned && !changes.ipv4 && !changes.ipv6 && !live {
                return Ok(());
            }
            let config = current.config.ok_or(SubmitError::Unavailable)?;
            state
                .reconcile(config, None, current.config_revision, Some(&changes))
                .map(|_| ())
        })?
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

    /// Project first, commit intent once, then reconcile against the live recipients.
    fn reconcile(
        &self,
        next: CanonicalConfig,
        commit: Option<&ConfigEdit>,
        mut revision: u64,
        refresh: Option<&crate::runtime::Changes>,
    ) -> Result<SaveResult, SaveError> {
        let snapshot = self.snapshot();
        let old = snapshot.config.as_ref().ok_or(SubmitError::Unavailable)?;
        let mut runner =
            RealPhaseRunner::new_with_ports(None, self.kmod_ctl_path.clone(), self.ports_enabled());
        runner.native = self.native_handle();
        let selected = runner
            .native
            .as_ref()
            .and_then(|n| n.lock().expect("native boot").selected());
        // Intent only matters when there is no recipient. A live receiver
        // always compares the actual UID-resolved wire.
        let native_requested = commit.is_some_and(|edit| touches_native(edit, old));
        let refresh_native = refresh.is_none_or(|c| {
            (c.native
                || c.packages
                || snapshot.runtime.native.policy
                    == ApplyState::Unavailable(ApplyError::ReceiverChanged))
                && selected.is_some_and(|b| b != NativeBackend::Zygisk)
                && selected == snapshot.backend.active
                && !snapshot.backend.runtime_conflict
                && snapshot.backend.observed_freshness
                    == vpnhide_core_rpc::ObservationFreshness::Current
        });
        let native = if refresh_native
            && self.native_enabled()
            && (native_requested || selected.is_some())
        {
            runner.native_wire = match self.admit_native_capacity(&next) {
                Ok(projected) => projected,
                Err(err) if refresh.is_none() && native_requested => return Err(err.into()),
                Err(_) => None,
            };
            match &runner.native_wire {
                Some((backend, wire)) => {
                    let id = self.native_identity(*backend, wire);
                    !snapshot.runtime.native.policy.matches(&id)
                }
                None => native_requested || refresh.is_some() || selected.is_some(),
            }
        } else {
            native_requested
        };

        let wants_ports = next.apps.values().any(|a| a.ports);
        let had_ports = old.apps.values().any(|a| a.ports);
        let prior = snapshot.runtime.ports;
        let mut projection_failure = None;
        let refresh_ports = refresh.is_none_or(|c| c.packages || c.ipv4 || c.ipv6);
        let ports = if refresh_ports && self.ports_enabled() && (wants_ports || had_ports) {
            match PortsProjection::resolve(&next) {
                Ok(projection) if projection.matches(prior) => false,
                Ok(mut projection) => {
                    projection.previous = prior;
                    runner.ports_projection = Some(projection);
                    true
                }
                Err(error) => {
                    projection_failure = Some(error.reason);
                    true
                }
            }
        } else {
            wants_ports != had_ports
        };
        if commit.is_some() {
            revision = revision
                .checked_add(1)
                .ok_or(SaveError::StorageUnavailable)?;
        }
        if commit.is_none() && !native && !ports {
            return Ok(SaveResult {
                revision,
                native: None,
                ports: None,
            });
        }
        let ticket = self.dispatch_fence.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(edit) = commit {
            self.persist_settings(&next)?;
            let mut store = self.engine.store.lock().expect("config mutex");
            store.config = Some(next.clone());
            store.config_revision = revision;
            store.journal.config_revision = revision;
            config_edit::note_writes(
                &mut store.field_revisions,
                &config_edit::write_set(edit),
                revision,
            );
            if store.field_revisions.len() > vpnhide_core_rpc::MAX_BATCH_EDITS {
                store.journal.conflict_floor = revision;
                store.field_revisions.clear();
            }
        }
        self.publisher.update(|s| {
            if commit.is_some() {
                s.config = Some(next.clone());
                s.config_revision = revision;
            }
            if native {
                s.runtime.native.policy = ApplyState::Applying;
                s.native_view.delivery = None;
                s.backend.applied = None;
            }
            if ports {
                if let Some(projection) = &runner.ports_projection {
                    if !prior.ipv4.matches(&projection.ipv4) {
                        s.runtime.ports.ipv4 = ApplyState::Applying;
                    }
                    if !prior.ipv6.matches(&projection.ipv6) {
                        s.runtime.ports.ipv6 = ApplyState::Applying;
                    }
                } else {
                    s.runtime.ports = PortsRuntime::both(ApplyState::Applying);
                }
            }
        });
        crate::recovery::maybe_delay_for_test("save-delivery");
        let ports = ports.then(|| {
            let status = if !self.ports_enabled() {
                PortsRuntime::both(ApplyState::Unavailable(ApplyError::DeliveryDisabled))
            } else if snapshot.held_resources.contains(&ConfigPhase::Ports) {
                PortsRuntime::both(ApplyState::Unavailable(ApplyError::Maintenance))
            } else if let Some(reason) = projection_failure {
                PortsRuntime::both(ApplyState::Unavailable(reason))
            } else if self.dispatch_fence.load(Ordering::SeqCst) != ticket {
                PortsRuntime::both(ApplyState::Unavailable(ApplyError::DispatchCancelled))
            } else {
                runner.run(ConfigPhase::Ports, &next);
                self.publish_native_boot(None);
                runner
                    .ports_runtime
                    .get()
                    .expect("enabled Ports produces a report")
            };
            self.publisher.update(|s| s.runtime.ports = status);
            status
        });
        let native = native.then(|| {
            let status = self.reconcile_native(&runner, &next, ticket, revision);
            self.publisher.update(|s| s.runtime.native.policy = status);
            self.snapshot().runtime.native.policy
        });
        Ok(SaveResult {
            revision,
            native,
            ports,
        })
    }

    pub(super) fn native_identity(&self, backend: NativeBackend, wire: &str) -> NativePolicyId {
        let receiver = match backend {
            NativeBackend::Builtin | NativeBackend::Kmod => self
                .kmod_ctl_path
                .as_deref()
                .and_then(crate::runtime::identity),
            NativeBackend::Kpm | NativeBackend::Zygisk => None,
        };
        crate::runtime::native_id(backend, wire, receiver)
    }

    fn reconcile_native(
        &self,
        runner: &RealPhaseRunner,
        next: &CanonicalConfig,
        ticket: u64,
        revision: u64,
    ) -> ApplyState<NativePolicyId> {
        let snapshot = self.snapshot();
        if snapshot.backend.runtime_conflict {
            return ApplyState::Unavailable(ApplyError::NativeConflict);
        }
        if snapshot.maintenance_guard.blocks_runtime()
            || snapshot.held_resources.iter().any(|p| {
                matches!(
                    p,
                    ConfigPhase::Native | ConfigPhase::Secret | ConfigPhase::Maintenance
                )
            })
        {
            return ApplyState::Unavailable(ApplyError::Maintenance);
        }
        if self.dispatch_fence.load(Ordering::SeqCst) != ticket {
            return ApplyState::Unavailable(ApplyError::DispatchCancelled);
        }
        let Some(backend) = runner
            .native
            .as_ref()
            .and_then(|n| n.lock().expect("native boot").selected())
        else {
            return ApplyState::Unavailable(ApplyError::NativeUnavailable);
        };
        let Some((owner, wire)) = &runner.native_wire else {
            return ApplyState::Unavailable(ApplyError::Projection);
        };
        if *owner != backend {
            return ApplyState::Unavailable(ApplyError::ReceiverChanged);
        }
        if backend == NativeBackend::Zygisk {
            // Grant publication still owns a durable generation and recovery.
            let Ok(op) = self.issue_operation_id_direct() else {
                return ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown);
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
                return ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown);
            }
            return self.snapshot().runtime.native.policy;
        }
        let policy = self.native_identity(backend, wire);
        let outcome = runner.run(ConfigPhase::Native, next);
        if self.native_identity(backend, wire) != policy {
            return ApplyState::Uncertain(ApplyError::ReceiverChanged);
        }
        self.publisher.update(|s| {
            crate::native_status::publish_delivery(
                &mut s.native_view,
                None,
                revision,
                outcome,
                Some((backend, wire)),
            );
            s.runtime.native.policy = crate::runtime::native_outcome(outcome, Some(policy));
        });
        self.publish_native_boot((outcome == PhaseOutcome::Confirmed).then_some(backend));
        self.snapshot().runtime.native.policy
    }
}
