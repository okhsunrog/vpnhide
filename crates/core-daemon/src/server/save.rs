//! Ordinary field edits. A save has one caller and one direct reply. The
//! canonical rename is its only commit point. Recovery reads the file afresh.
use super::*;
use crate::runtime::{Inventory, PortsProjection};
use vpnhide_core_rpc::{
    ApplyError, ApplyState, ConfigAppField, ConfigSetField, ConfigToggle, NativeBackend,
    NativePolicyId, PortsRuntime, SaveError, SaveRequest, SaveResult,
};

/// Limit each request to its own recipients. Boot must not touch the firewall
/// before netd is ready, and observation never creates a Zygisk grant.
pub(super) enum Reconcile<'a> {
    Save(Option<&'a ConfigEdit>),
    Observed(&'a crate::runtime::Changes),
    BootNative,
    Repair,
    PersistOnly(&'a ConfigEdit),
}

pub(super) enum NativePlan {
    Deliver(NativeBackend, String),
    Unavailable(ApplyError),
    OverCapacity(vpnhide_core_rpc::NativeCapacityReport),
}

impl NativePlan {
    pub(super) fn wire(self) -> Option<(NativeBackend, String)> {
        match self {
            Self::Deliver(backend, wire) => Some((backend, wire)),
            Self::Unavailable(_) | Self::OverCapacity(_) => None,
        }
    }
}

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
        let debug = self.debug_lease_held();
        let (next, revision, changed) = {
            let store = self.engine.store.lock().expect("config mutex");
            store.edits.check(base, store.config_revision, &edit)?;
            let current = store.config.as_ref().ok_or(SubmitError::Unavailable)?;
            let mut next = apply_canonical_edit(current, &edit);
            if debug {
                next.debug = true;
            }
            let changed = *current != next;
            (next, store.config_revision, changed)
        };
        config_edit::validate_candidate(&next)
            .map_err(|reason| SubmitError::Rejected { reason })?;
        self.reconcile(next, revision, Reconcile::Save(changed.then_some(&edit)))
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
        // Retry only the recipient waiting for a complete inventory. A PM
        // outage can outlive the one notification from packages.list.
        let retry_native = live
            && matches!(
                policy,
                ApplyState::Unavailable(ApplyError::ReceiverChanged | ApplyError::PackageInventory)
            );
        let retry_ports = before.runtime.ports.waiting_for_packages();
        if !retry_native && !retry_ports && changes == crate::runtime::Changes::default() {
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
                    if changes.ipv4 || changes.ipv6 {
                        s.runtime.ports.last_attempt = None;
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
            if !changes.packages && !retry_ports && !changes.ipv4 && !changes.ipv6 && !live {
                return Ok(());
            }
            let config = current.config.ok_or(SubmitError::Unavailable)?;
            state
                .reconcile(
                    config,
                    current.config_revision,
                    Reconcile::Observed(&changes),
                )
                .map(|_| ())
        })?
    }

    fn persist_settings(&self, candidate: &CanonicalConfig) -> Result<(), SaveError> {
        let path = self
            .config_path
            .as_deref()
            .ok_or(SaveError::StorageUnavailable)?;
        crate::recovery::maybe_crash_for_test("save-before-write");
        match config_file::commit(path, candidate) {
            Ok(()) => {}
            Err(error) if config_file::is_post_rename_error(&error) => {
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

    /// Boot ownership and module-load recovery already ran. A running
    /// kernel receiver needs only the current projection, just like a Save.
    pub(crate) fn apply_native_at_boot(
        &self,
    ) -> Result<Option<crate::boot::NativePass>, SubmitError> {
        use vpnhide_core_rpc::recovery::permits_boot_phase;
        self.call_writer(|state| {
            let snapshot = state.snapshot();
            if snapshot.storage_fault.is_some() || snapshot.startup_error.is_some() {
                return Err(SubmitError::Unavailable);
            }
            let Some(config) = snapshot.config else {
                return Ok(None);
            };
            if snapshot.maintenance_guard.blocks_runtime()
                || !permits_boot_phase(ConfigPhase::Native, &snapshot.held_resources)
            {
                return Err(SubmitError::Busy);
            }
            if !state.native_enabled() {
                return Ok(None);
            }
            let authorization = state.native_handle().is_some_and(|handle| {
                let boot = handle.lock().expect("native boot");
                boot.pending_authentication() || boot.selected() == Some(NativeBackend::Zygisk)
            });
            let revision = snapshot.config_revision;
            let op = if authorization {
                let op = state.issue_operation_id_direct()?;
                state.execute_durable(
                    op,
                    BaseRef { revision },
                    DurableAction::AuthorizeNative,
                    None,
                    None,
                )?;
                Some(op)
            } else {
                state
                    .reconcile(config, revision, Reconcile::BootNative)
                    .map_err(|error| match error {
                        SaveError::Refused(error) => error,
                        SaveError::StorageUnavailable | SaveError::PersistenceUncertain => {
                            SubmitError::Unavailable
                        }
                    })?;
                None
            };
            Ok(Some(crate::boot::NativePass {
                policy: state.snapshot().runtime.native.policy,
                op,
            }))
        })?
    }

    /// A Save must fit both the current and any staged recipient. A
    /// background refresh only targets the current one. Never resolve two
    /// different UID inventories during one admission.
    pub(super) fn plan_native(
        &self,
        next: &CanonicalConfig,
        inventory: &Inventory,
        check_staged: bool,
    ) -> Result<NativePlan, SubmitError> {
        let fixed = if check_staged {
            self.engine
                .store
                .lock()
                .expect("config mutex")
                .journal
                .backend_choice
                .as_ref()
                .and_then(|r| match r.request.choice {
                    vpnhide_core_rpc::BackendChoice::Fixed { backend } => Some(backend),
                    _ => None,
                })
        } else {
            None
        };
        let current = self.native_handle().and_then(|handle| {
            let boot = handle.lock().expect("native boot");
            boot.selected()
                .or_else(|| boot.pending_authentication().then_some(NativeBackend::Kpm))
        });
        if current.is_none() && fixed.is_none() {
            return Ok(NativePlan::Unavailable(ApplyError::NativeUnavailable));
        }
        let unavailable = || SubmitError::Rejected {
            reason: "staged_backend_projection_unavailable".into(),
        };
        let config = vpnhide_activator::parse_canonical(&config_file::to_json_string(next))
            .map_err(|_| unavailable())?;
        let project = |backend: NativeBackend| {
            let family = crate::activation::family_of(backend);
            let empty = vpnhide_activator::PackageUidMap::default();
            let packages = if vpnhide_activator::has_native_targets(&config, family) {
                match inventory.packages() {
                    Ok(packages) => packages,
                    Err(_) if fixed == Some(backend) => return Err(unavailable()),
                    Err(_) => return Ok(NativePlan::Unavailable(ApplyError::PackageInventory)),
                }
            } else {
                &empty
            };
            let wire = vpnhide_activator::project_native_with_resolver_for_family(
                &config, packages, family,
            )
            .map_err(|error| {
                SubmitError::NativeCapacityExceeded(crate::activation::capacity_report(&error))
            })?;
            let capacity = family.limits().wire_bytes;
            if wire.len() > capacity {
                return Err(SubmitError::Rejected {
                    reason: format!(
                        "native control payload needs {} bytes; {backend:?} capacity is {capacity}",
                        wire.len()
                    ),
                });
            }
            Ok(NativePlan::Deliver(backend, wire))
        };
        if let Some(staged) = fixed.filter(|&backend| Some(backend) != current) {
            project(staged)?;
        }
        match current {
            Some(backend) => project(backend),
            None => Ok(NativePlan::Unavailable(ApplyError::NativeUnavailable)),
        }
    }

    /// Project first, commit intent once, then reconcile against the live recipients.
    pub(super) fn reconcile(
        &self,
        next: CanonicalConfig,
        mut revision: u64,
        cause: Reconcile<'_>,
    ) -> Result<SaveResult, SaveError> {
        let snapshot = self.snapshot();
        let commit = match cause {
            Reconcile::Save(edit) => edit,
            Reconcile::PersistOnly(edit) => Some(edit),
            Reconcile::BootNative | Reconcile::Repair | Reconcile::Observed(_) => None,
        };
        let refresh = match cause {
            Reconcile::Observed(changes) => Some(changes),
            _ => None,
        };
        let old = snapshot.config.as_ref();
        let persist_only = matches!(cause, Reconcile::PersistOnly(_));
        let repair = matches!(cause, Reconcile::Repair);
        let handle = self.native_handle();
        let selected = handle
            .as_ref()
            .and_then(|n| n.lock().expect("native boot").selected());
        // Intent only matters when there is no recipient. A live receiver
        // always compares the actual UID-resolved wire.
        let inventory = Inventory::default();
        let native_requested = !persist_only
            && commit.is_some_and(|edit| old.is_none_or(|old| touches_native(edit, old)));
        let refresh_native = refresh.is_none_or(|c| {
            (c.native
                || c.packages
                || matches!(
                    snapshot.runtime.native.policy,
                    ApplyState::Unavailable(
                        ApplyError::ReceiverChanged | ApplyError::PackageInventory
                    )
                ))
                && selected.is_some_and(|b| b != NativeBackend::Zygisk)
                && selected == snapshot.backend.active
                && !snapshot.backend.runtime_conflict
                && snapshot.backend.observed_freshness
                    == vpnhide_core_rpc::ObservationFreshness::Current
        });
        let native = if !persist_only
            && refresh_native
            && self.native_enabled()
            && (repair
                || native_requested
                || selected.is_some()
                || matches!(cause, Reconcile::BootNative))
        {
            let plan = match self.plan_native(&next, &inventory, native_requested) {
                Ok(plan) => plan,
                Err(err) if native_requested => return Err(err.into()),
                Err(SubmitError::NativeCapacityExceeded(report)) => {
                    NativePlan::OverCapacity(report)
                }
                Err(_) => NativePlan::Unavailable(ApplyError::Projection),
            };
            match &plan {
                NativePlan::Deliver(backend, wire)
                    if !repair
                        && snapshot
                            .runtime
                            .native
                            .policy
                            .matches(&self.native_identity(*backend, wire)) =>
                {
                    None
                }
                NativePlan::Unavailable(reason)
                    if refresh.is_some()
                        && snapshot.runtime.native.policy == ApplyState::Unavailable(*reason) =>
                {
                    None
                }
                _ => Some(plan),
            }
        } else {
            native_requested.then_some(NativePlan::Unavailable(ApplyError::NativeUnavailable))
        };

        let wants_ports = next.apps.values().any(|a| a.ports);
        let had_ports = old.is_some_and(|old| old.apps.values().any(|a| a.ports));
        // An explicit Repair must also restore rules whose loss was not observed.
        let prior = if repair {
            &PortsRuntime::default()
        } else {
            &snapshot.runtime.ports
        };
        let refresh_ports =
            refresh.is_none_or(|c| c.packages || c.ipv4 || c.ipv6 || prior.waiting_for_packages());
        let ports = if persist_only || matches!(cause, Reconcile::BootNative) {
            None
        } else if snapshot.held_resources.contains(&ConfigPhase::Ports) {
            (wants_ports || had_ports).then_some(Err(ApplyError::Maintenance))
        } else if !self.ports_enabled() {
            (wants_ports != had_ports).then_some(Err(ApplyError::DeliveryDisabled))
        } else if refresh_ports && (repair || wants_ports || had_ports) {
            match PortsProjection::project(&next, &inventory) {
                Ok(projection) if projection.matches(prior) => None,
                Ok(mut projection) => {
                    projection.previous = prior.clone();
                    Some(Ok(projection))
                }
                Err(error)
                    if refresh.is_some()
                        && *prior == PortsRuntime::both(ApplyState::Unavailable(error.reason)) =>
                {
                    None
                }
                Err(error) => Some(Err(error.reason)),
            }
        } else {
            None
        };
        if commit.is_some() {
            revision = revision
                .checked_add(1)
                .ok_or(SaveError::StorageUnavailable)?;
        }
        if commit.is_none() && native.is_none() && ports.is_none() {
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
            store.edits.record(&config_edit::write_set(edit), revision);
        }
        self.publisher.update(|s| {
            if commit.is_some() {
                s.config = Some(next);
                s.config_revision = revision;
            }
            if native.is_some() {
                s.runtime.native.policy = ApplyState::Applying;
                s.native_view.delivery = None;
                s.backend.applied = None;
            }
            if let Some(plan) = &ports {
                s.runtime.ports.last_attempt = None;
                if let Ok(projection) = plan {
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
        let ports = ports.map(|plan| {
            let status = match plan {
                Err(reason) => PortsRuntime::both(ApplyState::Unavailable(reason)),
                Ok(_) if self.dispatch_fence.load(Ordering::SeqCst) != ticket => {
                    PortsRuntime::both(ApplyState::Unavailable(ApplyError::DispatchCancelled))
                }
                Ok(projection) => {
                    let (_, _, runtime) = crate::ports::deliver(
                        Ok(&projection),
                        vpnhide_core_rpc::PortsSource::Edit,
                        None,
                    );
                    runtime
                }
            };
            self.publisher.update(|s| s.runtime.ports = status.clone());
            status
        });
        let native = native.map(|plan| {
            let status = self.reconcile_native(handle.as_ref(), plan, ticket, revision);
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
        handle: Option<&operation::NativeBootHandle>,
        plan: NativePlan,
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
        let Some(handle) = handle else {
            return ApplyState::Unavailable(ApplyError::NativeUnavailable);
        };
        let Some(backend) = handle.lock().expect("native boot").selected() else {
            return ApplyState::Unavailable(ApplyError::NativeUnavailable);
        };
        let (owner, wire) = match plan {
            NativePlan::Deliver(owner, wire) => (owner, wire),
            NativePlan::Unavailable(reason) => return ApplyState::Unavailable(reason),
            NativePlan::OverCapacity(report) => {
                handle
                    .lock()
                    .expect("native boot")
                    .record_capacity_exceeded(report);
                self.publish_native_boot(None);
                return ApplyState::Failed(ApplyError::NativeCapacityExceeded);
            }
        };
        if owner != backend {
            return ApplyState::Unavailable(ApplyError::ReceiverChanged);
        }
        if backend == NativeBackend::Zygisk {
            // Grant publication still owns a durable generation and recovery.
            let Ok(op) = self.issue_operation_id_direct() else {
                return ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown);
            };
            if self
                .execute_durable(
                    op,
                    BaseRef { revision },
                    DurableAction::AuthorizeNative,
                    None,
                    None,
                )
                .is_err()
            {
                return ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown);
            }
            return self.snapshot().runtime.native.policy;
        }
        let policy = self.native_identity(backend, &wire);
        let outcome = crate::activation::deliver(
            &mut handle.lock().expect("native boot"),
            backend,
            &wire,
            None,
        );
        if self.native_identity(backend, &wire) != policy {
            return ApplyState::Uncertain(ApplyError::ReceiverChanged);
        }
        self.publisher.update(|s| {
            crate::native_status::publish_delivery(
                &mut s.native_view,
                None,
                revision,
                outcome.phase(),
                Some((backend, &wire)),
            );
            s.runtime.native.policy = outcome.policy(policy);
        });
        self.publish_native_boot(
            (outcome == crate::activation::Delivery::Confirmed).then_some(backend),
        );
        self.snapshot().runtime.native.policy
    }
}
