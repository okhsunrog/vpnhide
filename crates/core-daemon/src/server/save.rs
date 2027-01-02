//! Ordinary field edits. A save has one caller and one direct reply. The
//! canonical rename is its only commit point. Recovery reads the file afresh.
use super::*;
use crate::runtime::{PortsProjection, ProjectionInputs};
use vpnhide_activator::PackageUidMap;
use vpnhide_core_rpc::{
    ApplyError, ApplyState, AutomaticRole, ConfigAppField, ConfigSetField, ConfigToggle,
    ExistingApps, NativeBackend, NativeBinding, NativePolicyId, PortsRuntime, SaveError,
    SaveRequest, SaveResult, automatic_apps::apply_matches,
};

/// Limit each request to its own recipients. Boot must not touch the firewall
/// before netd is ready. Observation can refresh an existing Zygisk policy.
pub(super) enum Reconcile<'a> {
    Save {
        writes: &'a [config_edit::FieldPath],
        native_requested: bool,
    },
    Unchanged,
    Observed {
        native: bool,
        ports: bool,
        writes: &'a [config_edit::FieldPath],
    },
    BootNative,
    Repair,
    PersistOnly(&'a [config_edit::FieldPath]),
}

pub(super) enum NativePlan {
    Deliver {
        backend: NativeBackend,
        wire: String,
        worker_uid: Option<u32>,
    },
    Unavailable(ApplyError),
    OverCapacity(vpnhide_core_rpc::NativeCapacityReport),
}

impl NativePlan {
    pub(super) fn wire(self) -> Option<(NativeBackend, String)> {
        match self {
            Self::Deliver { backend, wire, .. } => Some((backend, wire)),
            Self::Unavailable(_) | Self::OverCapacity(_) => None,
        }
    }
}

/// Removing the last role still has a desired ruleset. Retry only a failed
/// empty delivery, without creating work on a fresh or disabled installation.
fn pending_ports_cleanup(ports: &PortsRuntime) -> bool {
    ports
        .last_attempt
        .as_ref()
        .is_some_and(|a| a.target_count == 0 && a.source == vpnhide_core_rpc::PortsSource::Edit)
        && [ports.ipv4, ports.ipv6]
            .iter()
            .any(|family| matches!(family, ApplyState::Failed(_) | ApplyState::Uncertain(_)))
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
        self.publisher.inspect(|s| {
            if s.storage_fault.is_some() || s.startup_error.is_some() {
                return Err(SaveError::StorageUnavailable);
            }
            if !vpnhide_core_rpc::recovery::allows_save(s) {
                return Err(SubmitError::Busy.into());
            }
            Ok(())
        })?;
        // Resolve "already installed" at the writer, never from a cached
        // picker. Missing even one profile would turn a keep into an opt-in.
        let single = match &edit {
            ConfigEdit::Batch { edits } if edits.len() == 1 => &edits[0],
            single => single,
        };
        let mut inventory = None;
        if let ConfigEdit::RussianApps { roles, .. } = single
            && self.publisher.inspect(|s| {
                s.config
                    .as_ref()
                    .is_some_and(|c| !roles.is_subset(&c.settings.russian_apps.roles))
            })
        {
            inventory =
                Some(
                    ProjectionInputs::read_packages().map_err(|_| SubmitError::Rejected {
                        reason: "package_inventory_unavailable".into(),
                    })?,
                );
        }
        let mut writes = config_edit::write_set(&edit);
        let (next, revision, cause) = {
            let store = self.engine.store.lock().expect("config mutex");
            let current = store.config.as_ref().ok_or(SubmitError::Unavailable)?;
            let mut next = apply_canonical_edit(current, &edit);
            let mut native_requested = touches_native(&edit, current);
            if let (ConfigEdit::RussianApps { roles, existing }, Some(packages)) =
                (single, inventory.as_ref())
            {
                let keep = match existing {
                    ExistingApps::Keep => roles
                        .difference(&current.settings.russian_apps.roles)
                        .copied()
                        .collect(),
                    ExistingApps::Include => Default::default(),
                };
                apply_matches(&mut next, packages.packages(), &keep);
                writes.extend(config_edit::changed_app_paths(current, &next));
                native_requested =
                    roles.contains(&AutomaticRole::Native) && next.apps != current.apps;
            }
            store
                .edits
                .check_paths(base, store.config_revision, Some(&writes))?;
            if !store.journal.debug_leases.is_empty() {
                next.debug = true;
            }
            let cause = if *current == next {
                Reconcile::Unchanged
            } else {
                Reconcile::Save {
                    writes: &writes,
                    native_requested,
                }
            };
            (next, store.config_revision, cause)
        };
        config_edit::validate_candidate(&next)
            .map_err(|reason| SubmitError::Rejected { reason })?;
        self.reconcile_resolved(next, revision, cause, inventory.map(Ok).as_ref())
    }

    pub(crate) fn reconcile_observation(
        &self,
        before: crate::runtime::WatchInput,
        changes: crate::runtime::Changes,
    ) -> Result<(), SaveError> {
        let recipient = &before.runtime.native;
        let running = matches!(recipient.state(), vpnhide_core_rpc::NativeState::Running(_));
        let kernel = recipient.selected().filter(|b| *b != NativeBackend::Zygisk);
        let live = running && kernel.is_some() && recipient.observation.current() == kernel;
        let policy = recipient.policy();
        let lost = recipient
            .watched_request()
            .filter(|id| Some(id.backend) == kernel)
            .and_then(|id| {
                let current = crate::runtime::receiver(id.backend, self.kmod_ctl_path.as_deref());
                if current != id.receiver {
                    Some(ApplyError::ReceiverChanged)
                } else if changes.packages && !live {
                    // Preserve a package event received while the selected
                    // recipient is unobservable. Project on its return.
                    Some(ApplyError::NativeUnavailable)
                } else {
                    None
                }
            });
        // A package event cannot opt into injection or replace a missing
        // authorization. Reproject only for the current, published recipient.
        let native = if recipient.selected() == Some(NativeBackend::Zygisk) {
            running
                && recipient.zygisk_lifecycle.as_ref().is_some_and(|state| {
                    state.publication == vpnhide_core_rpc::ZygiskPublication::Matching
                })
                && ((changes.packages && recipient.watched_request().is_some())
                    || policy == ApplyState::Unavailable(ApplyError::PackageInventory))
        } else {
            live && (changes.packages
                || lost.is_some()
                || matches!(
                    policy,
                    ApplyState::Unavailable(
                        ApplyError::ReceiverChanged
                            | ApplyError::PackageInventory
                            | ApplyError::NativeUnavailable
                            | ApplyError::NativeConflict
                    )
                ))
        };
        let ports = changes.packages
            || changes.ipv4
            || changes.ipv6
            || before.runtime.ports.waiting_for_packages()
            || (!before.watch_ports && pending_ports_cleanup(&before.runtime.ports));
        if lost.is_none() && !native && !ports {
            return Ok(());
        }
        let inventory =
            (changes.packages && before.automatic_apps).then(ProjectionInputs::read_packages);
        self.call_writer(move |state| {
            let current = state.snapshot();
            // Reject samples from an obsolete policy or receiver.
            if current.runtime != before.runtime
                || current.config_revision != before.config_revision
                || current.runtime.applying()
                || !current.operations_in_flight.is_empty()
                || current.config.is_none()
            {
                return Err(SaveError::Refused(SubmitError::Busy));
            }
            if lost.is_some() || changes.ipv4 || changes.ipv6 {
                state.publisher.update(|s| {
                    if let Some(reason) = lost {
                        s.runtime.native.invalidate(ApplyState::Unavailable(reason));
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
            if !native && !ports {
                return Ok(());
            }
            let config = current.config.ok_or(SubmitError::Unavailable)?;
            let observed = |next, writes: &[config_edit::FieldPath]| {
                state.reconcile_resolved(
                    next,
                    current.config_revision,
                    Reconcile::Observed {
                        native,
                        ports,
                        writes,
                    },
                    inventory.as_ref(),
                )
            };
            if let Some(Ok(packages)) = &inventory {
                let mut candidate = config.clone();
                apply_matches(&mut candidate, packages.packages(), &Default::default());
                if candidate != config {
                    config_edit::validate_candidate(&candidate)
                        .map_err(|reason| SubmitError::Rejected { reason })?;
                    let writes = config_edit::changed_app_paths(&config, &candidate);
                    return match observed(candidate, &writes) {
                        Err(SaveError::Refused(SubmitError::NativeCapacityExceeded(report))) => {
                            // Keep *all* previously configured apps on their current UIDs.
                            // Surface the refused expansion without committing a subset.
                            observed(config, &[])?;
                            let ticket = state.dispatch_fence.fetch_add(1, Ordering::SeqCst) + 1;
                            state.finish_direct_delivery(
                                crate::activation::Delivery::Projection(
                                    crate::activation::ProjectionError::Capacity(report),
                                ),
                                ticket,
                                current.config_revision,
                            );
                            Ok(())
                        }
                        result => result.map(|_| ()),
                    };
                }
            }
            observed(config, &[])?;
            // Do not advance the observer on an incomplete scan. A rule
            // with Java roles alone has no pending Native or Ports result.
            if matches!(inventory, Some(Err(_))) {
                return Err(SubmitError::Unavailable.into());
            }
            Ok(())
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
            let native = &snapshot.runtime.native;
            let authorization = native.selected() == Some(NativeBackend::Zygisk)
                || native
                    .boot
                    .as_ref()
                    .is_some_and(|boot| boot.pending_authentication());
            let revision = snapshot.config_revision;
            let op = if authorization {
                let op = state.issue_operation_id_direct()?;
                state.execute_durable(
                    op,
                    BaseRef { revision },
                    DurableAction::AuthorizeNative { zygisk_wire: None },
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
                policy: state.publisher.inspect(|s| s.runtime.native.policy()),
                op,
            }))
        })?
    }

    /// A Save must fit both the current and any staged recipient. A
    /// background refresh only targets the current one. Never resolve two
    /// different UID inventories during one admission.
    pub(super) fn plan_native(
        &self,
        inputs: &ProjectionInputs<'_>,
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
                .and_then(|r| r.request.choice.preference().backend())
        } else {
            None
        };
        let (current, unbound) = self.publisher.inspect(|s| {
            let native = &s.runtime.native;
            let current = native.selected().or_else(|| {
                native
                    .boot
                    .as_ref()
                    .is_some_and(|boot| boot.pending_authentication())
                    .then_some(NativeBackend::Kpm)
            });
            // A Save during boot changes intent, not the reason why Core
            // has not yet selected a receiver.
            let reason = match native.binding {
                NativeBinding::Unavailable(ApplyError::PackageInventory) => {
                    ApplyError::PackageInventory
                }
                _ => ApplyError::NativeUnavailable,
            };
            (current, NativePlan::Unavailable(reason))
        });
        if current.is_none() && fixed.is_none() {
            return Ok(unbound);
        }
        let unavailable = || SubmitError::Rejected {
            reason: "staged_backend_projection_unavailable".into(),
        };
        let config = inputs.policy().map_err(|_| unavailable())?;
        let project = |backend: NativeBackend| {
            let empty = vpnhide_activator::PackageUidMap::default();
            let packages = if vpnhide_activator::has_native_targets(config, backend) {
                match inputs.packages() {
                    Ok(packages) => packages,
                    Err(_) if fixed == Some(backend) => return Err(unavailable()),
                    Err(_) => return Ok(NativePlan::Unavailable(ApplyError::PackageInventory)),
                }
            } else {
                &empty
            };
            let wire = vpnhide_activator::project_native_with_resolver_for_family(
                config, packages, backend,
            )
            .map_err(|error| {
                SubmitError::NativeCapacityExceeded(crate::activation::capacity_report(&error))
            })?;
            let capacity = backend.limits().wire_bytes;
            if wire.len() > capacity {
                return Err(SubmitError::Rejected {
                    reason: format!(
                        "native control payload needs {} bytes; {backend:?} capacity is {capacity}",
                        wire.len()
                    ),
                });
            }
            Ok(NativePlan::Deliver {
                backend,
                wire,
                worker_uid: packages.owner_uid(vpnhide_migration_policy::APP_PACKAGE),
            })
        };
        if let Some(staged) = fixed.filter(|&backend| Some(backend) != current) {
            project(staged)?;
        }
        match current {
            Some(backend) => project(backend),
            None => Ok(unbound),
        }
    }

    /// Project first, commit intent once, then reconcile against the live recipients.
    pub(super) fn reconcile(
        &self,
        next: CanonicalConfig,
        revision: u64,
        cause: Reconcile<'_>,
    ) -> Result<SaveResult, SaveError> {
        self.reconcile_resolved(next, revision, cause, None)
    }

    fn reconcile_resolved(
        &self,
        next: CanonicalConfig,
        mut revision: u64,
        cause: Reconcile<'_>,
        inventory: Option<&Result<PackageUidMap, String>>,
    ) -> Result<SaveResult, SaveError> {
        let commit = match cause {
            Reconcile::Observed { writes, .. } if !writes.is_empty() => Some(writes),
            Reconcile::Save { writes, .. } | Reconcile::PersistOnly(writes) => Some(writes),
            Reconcile::Unchanged
            | Reconcile::BootNative
            | Reconcile::Repair
            | Reconcile::Observed { .. } => None,
        };
        let refresh = matches!(cause, Reconcile::Observed { .. });
        let persist_only = matches!(cause, Reconcile::PersistOnly(_));
        let repair = matches!(cause, Reconcile::Repair);
        // Intent only matters when there is no recipient. A live receiver
        // always compares the actual UID-resolved wire.
        let inputs = ProjectionInputs::new(&next).with_inventory(inventory);
        // Keep the publication borrowed only for the in-memory comparison.
        // PackageManager, control-node inspection and firewall work can block.
        let native_requested = matches!(
            cause,
            Reconcile::Save {
                native_requested: true,
                ..
            }
        ) || (refresh
            && commit.is_some()
            && next
                .settings
                .russian_apps
                .roles
                .contains(&AutomaticRole::Native));
        let (selected, delivered) = self
            .publisher
            .inspect(|s| (s.runtime.native.selected(), s.runtime.native.policy()));
        // Automatic selection already has a complete UID map, even before a
        // backend is selected or while delivery is paused. Don't store a group
        // that would prevent the entire policy from applying on the next boot.
        let skip_native = matches!(cause, Reconcile::Observed { native: false, .. });
        if native_requested
            && (selected.is_none() || skip_native)
            && let Some(Ok(packages)) = inventory
            && let Some(overflow) = vpnhide_activator::unavoidable_native_overflow(
                inputs
                    .policy()
                    .map_err(|reason| SubmitError::Rejected { reason })?,
                packages,
                selected,
            )
        {
            return Err(
                SubmitError::NativeCapacityExceeded(crate::activation::capacity_report(&overflow))
                    .into(),
            );
        }
        let native = if !persist_only
            && !skip_native
            && self.native_enabled()
            && (repair
                || native_requested
                || selected.is_some()
                || matches!(cause, Reconcile::BootNative))
        {
            let plan = match self.plan_native(&inputs, native_requested) {
                Ok(plan) => plan,
                Err(err) if native_requested => return Err(err.into()),
                Err(SubmitError::NativeCapacityExceeded(report)) => {
                    NativePlan::OverCapacity(report)
                }
                Err(_) => NativePlan::Unavailable(ApplyError::Projection),
            };
            match &plan {
                NativePlan::Deliver {
                    backend,
                    wire,
                    worker_uid,
                } if !repair && delivered.matches(&self.native_identity(*backend, wire)) => {
                    self.diagnostics
                        .projected_worker(&self.publisher, *worker_uid);
                    None
                }
                NativePlan::Unavailable(reason)
                    if refresh && delivered == ApplyState::Unavailable(*reason) =>
                {
                    None
                }
                _ => Some(plan),
            }
        } else {
            native_requested.then_some(NativePlan::Unavailable(ApplyError::NativeUnavailable))
        };

        let wants_ports = next.apps.values().any(|a| a.ports);
        let (had_ports, ports_held, prior) = self.publisher.inspect(|s| {
            let had_ports = s
                .config
                .as_ref()
                .is_some_and(|old| old.apps.values().any(|a| a.ports));
            // An explicit Repair must also restore rules whose loss was not observed.
            let prior = if repair {
                PortsRuntime::default()
            } else {
                s.runtime.ports.clone()
            };
            (
                had_ports,
                s.held_resources.contains(&ConfigPhase::Ports),
                prior,
            )
        });
        let ports = if persist_only
            || matches!(
                cause,
                Reconcile::BootNative | Reconcile::Observed { ports: false, .. }
            ) {
            None
        } else if ports_held {
            (wants_ports || had_ports).then_some(Err(ApplyError::Maintenance))
        } else if !self.ports_enabled() {
            (wants_ports != had_ports).then_some(Err(ApplyError::DeliveryDisabled))
        } else if repair
            || wants_ports
            || had_ports
            || ((refresh || matches!(cause, Reconcile::Unchanged)) && pending_ports_cleanup(&prior))
        {
            match PortsProjection::project(&inputs) {
                Ok(projection) if projection.matches(&prior) => None,
                Ok(mut projection) => {
                    projection.previous = prior;
                    Some(Ok(projection))
                }
                Err(error)
                    if refresh && prior == PortsRuntime::both(ApplyState::Unavailable(error)) =>
                {
                    None
                }
                Err(error) => Some(Err(error)),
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
                settings_changed: false,
                native: None,
                ports: None,
            });
        }
        let ticket = self.dispatch_fence.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(writes) = commit {
            self.persist_settings(&next)?;
            let mut store = self.engine.store.lock().expect("config mutex");
            store.config = Some(next.clone());
            store.config_revision = revision;
            store.journal.config_revision = revision;
            store.edits.record(writes, revision);
        }
        self.publisher.update(|s| {
            if commit.is_some() {
                s.config = Some(next);
                s.config_revision = revision;
            }
            if native.is_some() {
                s.runtime.native.invalidate(ApplyState::Applying);
            }
            if let Some(plan) = &ports {
                s.runtime.ports.last_attempt = None;
                if let Ok(projection) = plan {
                    if !projection.previous.ipv4.matches(&projection.ipv4) {
                        s.runtime.ports.ipv4 = ApplyState::Applying;
                    }
                    if !projection.previous.ipv6.matches(&projection.ipv6) {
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
            // The published Applying state keeps diagnostics out until this
            // attempt finishes, including a failed delivery that needs reporting.
            if let NativePlan::Deliver { worker_uid, .. } = &plan {
                self.diagnostics
                    .projected_worker(&self.publisher, *worker_uid);
            }
            let status = self.reconcile_native(plan, ticket, revision);
            // Dispatch publishes its own confirmation with attempt metadata.
            // A refusal before dispatch must also finish the pending state.
            self.publisher.update_if_changed(|s| {
                let active = &mut s.runtime.native;
                if active.policy() != ApplyState::Applying || status == ApplyState::Applying {
                    return false;
                }
                active.invalidate(status);
                true
            });
            status
        });
        Ok(SaveResult {
            revision,
            settings_changed: commit.is_some(),
            native,
            ports,
        })
    }

    pub(super) fn native_identity(&self, backend: NativeBackend, wire: &str) -> NativePolicyId {
        let receiver = crate::runtime::receiver(backend, self.kmod_ctl_path.as_deref());
        crate::runtime::native_id(backend, wire, receiver)
    }

    fn reconcile_native(
        &self,
        plan: NativePlan,
        ticket: u64,
        revision: u64,
    ) -> ApplyState<NativePolicyId> {
        let blocked = self.publisher.inspect(|s| {
            if matches!(
                s.runtime.native.state(),
                vpnhide_core_rpc::NativeState::Conflict(_)
            ) {
                Some(ApplyError::NativeConflict)
            } else if s.maintenance_guard.blocks_runtime()
                || s.held_resources.iter().any(|p| {
                    matches!(
                        p,
                        ConfigPhase::Native | ConfigPhase::Secret | ConfigPhase::Maintenance
                    )
                })
            {
                Some(ApplyError::Maintenance)
            } else {
                None
            }
        });
        if let Some(reason) = blocked {
            return ApplyState::Unavailable(reason);
        }
        if self.dispatch_fence.load(Ordering::SeqCst) != ticket {
            return ApplyState::Unavailable(ApplyError::DispatchCancelled);
        }
        let (owner, wire) = match plan {
            NativePlan::Deliver { backend, wire, .. } => (backend, wire),
            NativePlan::Unavailable(reason) => return ApplyState::Unavailable(reason),
            NativePlan::OverCapacity(report) => {
                return self.finish_direct_delivery(
                    crate::activation::Delivery::Projection(
                        crate::activation::ProjectionError::Capacity(report),
                    ),
                    ticket,
                    revision,
                );
            }
        };
        let Some(mut boot) = self.native_context() else {
            return ApplyState::Unavailable(ApplyError::NativeUnavailable);
        };
        let Some(backend) = boot.selected() else {
            return ApplyState::Unavailable(ApplyError::NativeUnavailable);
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
                    DurableAction::AuthorizeNative {
                        zygisk_wire: Some(wire),
                    },
                    None,
                    None,
                )
                .is_err()
            {
                return ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown);
            }
            return self.publisher.inspect(|s| s.runtime.native.policy());
        }
        let outcome = crate::activation::deliver(&mut boot, backend, &wire, None);
        self.finish_direct_delivery(outcome, ticket, revision)
    }

    fn finish_direct_delivery(
        &self,
        delivery: crate::activation::Delivery,
        ticket: u64,
        revision: u64,
    ) -> ApplyState<NativePolicyId> {
        self.publisher.update(|s| {
            delivery.publish(
                &mut s.runtime.native,
                vpnhide_core_rpc::DeliveryId::Direct(ticket),
                revision,
            );
        });
        self.publisher.inspect(|s| s.runtime.native.policy())
    }
}
