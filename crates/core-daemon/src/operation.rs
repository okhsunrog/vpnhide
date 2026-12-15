//! Phase plans for core-owned commands. Persistence and coupled secret/cleanup
//! effects are dependencies; Native and Ports remain independent after known
//! failures. A confirmed Persist remains saved when a later apply fails.
//!
//! Effects are fenced by durable intent before dispatch. Returned Unknown receipts
//! remain historical facts. Explicit desired-state repair can supersede held
//! resources without replaying the interrupted command.

use std::path::PathBuf;

use vpnhide_core_rpc::{CanonicalConfig, ConfigPhase, PhaseOutcome, PhaseRecord};

use crate::config_file;

/// Runs one phase of an operation against the candidate config and reports its outcome.
/// The production runner owns canonical, backend, firewall and fixed root effects.
/// Tests inject a runner with scripted phase outcomes.
pub trait PhaseRunner {
    fn run(&self, phase: ConfigPhase, candidate: &CanonicalConfig) -> PhaseOutcome;
}

/// Observes phase boundaries so a durable journal can sync evidence before/after effects.
/// `before` runs immediately prior to dispatching a phase that may mutate external state;
/// returning `Err` aborts that phase as the given outcome (typically `FailedKnown`).
pub trait PhaseHook {
    fn before(&mut self, phase: ConfigPhase) -> Result<(), PhaseOutcome>;
    fn after(&mut self, phase: ConfigPhase, outcome: PhaseOutcome) -> Result<(), PhaseOutcome>;
}

/// What an admitted edit needs to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    /// Durable config only (no native control node, or config unchanged).
    PersistOnly,
    /// Persist then activate (config changed and a control node is configured).
    PersistThenNative,
    /// Persist then Ports (config changed, Ports opted in, no native node).
    PersistThenPorts,
    /// Persist, Native, then Ports.
    PersistThenNativeThenPorts,
    /// Activation repair: re-apply native policy without rewriting canonical config.
    NativeOnly,
    /// Ports-only repair / re-apply without rewriting canonical config.
    PortsOnly,
    /// Repair with both Native and Ports (no Persist).
    NativeThenPorts,
}

/// The phase plan for an edit, in [`ConfigPhase`] order.
/// These common plans compose desired-state persistence and independent runtime
/// resources. Command admission adds coupled Secret/Cleanup dependencies.
pub fn plan_for(native: bool) -> Vec<ConfigPhase> {
    plan_kind(if native {
        PlanKind::PersistThenNative
    } else {
        PlanKind::PersistOnly
    })
}

pub fn plan_kind(kind: PlanKind) -> Vec<ConfigPhase> {
    match kind {
        PlanKind::PersistOnly => vec![ConfigPhase::Persist],
        PlanKind::PersistThenNative => vec![ConfigPhase::Persist, ConfigPhase::Native],
        PlanKind::PersistThenPorts => vec![ConfigPhase::Persist, ConfigPhase::Ports],
        PlanKind::PersistThenNativeThenPorts => {
            vec![
                ConfigPhase::Persist,
                ConfigPhase::Native,
                ConfigPhase::Ports,
            ]
        }
        PlanKind::NativeOnly => vec![ConfigPhase::Native],
        PlanKind::PortsOnly => vec![ConfigPhase::Ports],
        PlanKind::NativeThenPorts => vec![ConfigPhase::Native, ConfigPhase::Ports],
    }
}

/// What running a plan produced: the per-phase record, the settled outcome, and whether the
/// candidate was durably persisted (so the caller commits it into the in-memory store).
pub struct PlanOutcome {
    pub phases: Vec<PhaseRecord>,
    pub settled: PhaseOutcome,
    /// True iff `Persist` confirmed *a real change* — the caller should commit the candidate
    /// and bump the revision. A no-op edit persists nothing and leaves this false.
    pub persisted: bool,
}

/// Run `plan` in order against `candidate`. `changed` is whether the candidate differs from
/// the current durable config: a no-op edit's `Persist` is trivially satisfied (the durable
/// config already equals the candidate) and performs no write.
pub fn run_plan(
    plan: &[ConfigPhase],
    candidate: &CanonicalConfig,
    changed: bool,
    runner: &dyn PhaseRunner,
) -> PlanOutcome {
    run_plan_hooked(plan, candidate, changed, runner, None)
}

/// Like [`run_plan`], but notifies `hook` before each dispatched effect and after each
/// outcome so a journal can make evidence durable at crash boundaries.
pub fn run_plan_hooked(
    plan: &[ConfigPhase],
    candidate: &CanonicalConfig,
    changed: bool,
    runner: &dyn PhaseRunner,
    mut hook: Option<&mut dyn PhaseHook>,
) -> PlanOutcome {
    let mut phases = Vec::with_capacity(plan.len());
    let mut settled = PhaseOutcome::Confirmed;
    let mut persisted = false;

    for (i, &phase) in plan.iter().enumerate() {
        // A no-op edit's Persist needs no write — the durable config already matches.
        let outcome = if phase == ConfigPhase::Persist && !changed {
            PhaseOutcome::Confirmed
        } else {
            let blocked = hook.as_mut().and_then(|h| h.before(phase).err());
            match blocked {
                Some(fail) => fail,
                None => {
                    let mut outcome = runner.run(phase, candidate);
                    if let Some(h) = hook.as_mut()
                        && let Err(uncertain) = h.after(phase, outcome)
                    {
                        outcome = uncertain;
                    }
                    outcome
                }
            }
        };
        phases.push(PhaseRecord { phase, outcome });

        if phase == ConfigPhase::Persist && outcome == PhaseOutcome::Confirmed {
            persisted = changed;
        }

        // Persist is a dependency. Native and Ports are independent once desired
        // state is durable: a known Native failure must still permit Ports.
        if outcome != PhaseOutcome::Confirmed
            && (outcome == PhaseOutcome::Unknown
                || settled == PhaseOutcome::Confirmed
                || (outcome == PhaseOutcome::FailedKnown && settled != PhaseOutcome::Unknown))
        {
            settled = outcome;
        }
        if outcome != PhaseOutcome::Confirmed
            && !(outcome == PhaseOutcome::FailedKnown
                && matches!(phase, ConfigPhase::Native | ConfigPhase::Ports))
        {
            // Stop the plan; everything after a non-confirmed phase stays NotAttempted so the
            // record still shows what was never reached.
            for &rest in &plan[i + 1..] {
                phases.push(PhaseRecord {
                    phase: rest,
                    outcome: PhaseOutcome::NotAttempted,
                });
            }
            break;
        }
    }

    PlanOutcome {
        phases,
        settled,
        persisted,
    }
}

/// Runs persistence, the selected native backend, Ports and fixed typed effects.
/// Host tests may disable paths. Production never substitutes an arbitrary shell
/// command for one of these operations.
pub struct RealPhaseRunner {
    pub effect_paths: Option<crate::effects::EffectPaths>,
    pub effects: Vec<(ConfigPhase, vpnhide_core_rpc::RootEffect)>,
    pub maintenance: Option<crate::maintenance::MaintenancePlan>,
    maintenance_report: std::cell::RefCell<Option<crate::maintenance::MaintenanceReport>>,
    pub reset_config: bool,
    pub remember_secret: bool,
    pub epoch: u64,
    pub config_path: Option<PathBuf>,
    /// The kernel control node to deliver `Native` to. `None` disables native delivery
    /// entirely (the dev sandbox default — it never touches the real `/proc/vpnhide_ctl`).
    pub kmod_ctl_path: Option<PathBuf>,
    /// When true, `Ports` runs the real apply path (env `VPNHIDE_PORTS`).
    pub ports_enabled: bool,
    /// This boot's fixed native decision. `None` = native management disabled.
    pub native: Option<NativeBootHandle>,
    pub recover_startup: bool,
    startup: std::cell::RefCell<Option<crate::native_boot::prepared::Prepared>>,
    startup_result: std::cell::RefCell<Option<crate::journal::NativeStartupResult>>,
    /// Where a Ports pass came from (boot passes set this; edits default to `Edit`).
    pub ports_source: vpnhide_core_rpc::PortsSource,
    /// Whether netd's chains existed before a boot Ports pass.
    pub ports_netd_ready: Option<bool>,
    /// A wire admission already projected for this backend (the Save capacity check), so
    /// the Native phase does not resolve packages twice. Ignored for any other backend.
    pub native_wire: Option<(vpnhide_core_rpc::NativeBackend, String)>,
    prepared_native: std::cell::RefCell<
        Option<Result<crate::journal::NativeIntent, crate::activation::ProjectionError>>,
    >,
    selected: std::cell::Cell<Option<vpnhide_core_rpc::NativeBackend>>,
    pub(crate) ports_projection: Option<crate::runtime::PortsProjection>,
    pub(crate) ports_runtime: std::cell::Cell<Option<vpnhide_core_rpc::PortsRuntime>>,
    ports_report: std::cell::RefCell<Option<vpnhide_core_rpc::PortsFamilyReport>>,
}

/// Shared handle to the per-boot native decision.
pub type NativeBootHandle = std::sync::Arc<std::sync::Mutex<crate::native_boot::NativeBoot>>;

impl RealPhaseRunner {
    pub fn new(config_path: Option<PathBuf>, kmod_ctl_path: Option<PathBuf>) -> Self {
        Self::new_with_ports(
            config_path,
            kmod_ctl_path,
            crate::ports::ports_enabled_from_env(),
        )
    }

    pub fn new_with_ports(
        config_path: Option<PathBuf>,
        kmod_ctl_path: Option<PathBuf>,
        ports_enabled: bool,
    ) -> Self {
        Self {
            effect_paths: None,
            effects: Vec::new(),
            maintenance: None,
            maintenance_report: std::cell::RefCell::new(None),
            reset_config: false,
            remember_secret: true,
            epoch: 0,
            config_path,
            kmod_ctl_path,
            ports_enabled,
            native: None,
            recover_startup: false,
            startup: std::cell::RefCell::new(None),
            startup_result: std::cell::RefCell::new(None),
            ports_source: vpnhide_core_rpc::PortsSource::Edit,
            ports_netd_ready: None,
            native_wire: None,
            prepared_native: std::cell::RefCell::new(None),
            selected: std::cell::Cell::new(None),
            ports_projection: None,
            ports_runtime: Default::default(),
            ports_report: std::cell::RefCell::new(None),
        }
    }

    pub fn maintenance_report(&self) -> Option<crate::maintenance::MaintenanceReport> {
        self.maintenance_report.borrow().clone()
    }
    pub fn selected(&self) -> Option<vpnhide_core_rpc::NativeBackend> {
        self.selected.get()
    }

    /// Preparation is read-only with respect to runtime effects and runs immediately
    /// before the Native intent write, after a possible Secret phase has completed.
    pub fn prepare_startup(
        &self,
        journal: &crate::journal::Journal,
        candidate: &CanonicalConfig,
        op: vpnhide_core_rpc::OperationId,
    ) -> Result<
        Option<crate::journal::NativeStartup>,
        crate::native_boot::prepared::PreparationFailure,
    > {
        let Some(handle) = &self.native else {
            return Ok(None);
        };
        let boot = handle.lock().expect("native boot");
        if !self.recover_startup && !boot.pending_authentication() {
            return Ok(None);
        }
        let filesystem_hiding = candidate
            .settings
            .optional_features
            .contains(crate::config_edit::FILESYSTEM_FEATURE);
        let prepared = crate::native_boot::prepared::Prepared::scan(
            boot.env.clone(),
            filesystem_hiding,
            Some(candidate),
        )?;
        let evidence = prepared.intent.selection_evidence.clone().map(Box::new);
        if let Some(previous) = &journal.native_startup
            && previous.uncertain()
        {
            prepared.permit_recovery(previous).map_err(|reason| {
                crate::native_boot::prepared::PreparationFailure {
                    reason,
                    evidence: evidence.clone(),
                }
            })?;
        }
        let prepared = prepared
            .admit(journal, self.recover_startup)
            .map_err(|reason| crate::native_boot::prepared::PreparationFailure {
                reason,
                evidence: evidence.clone(),
            })?;
        self.bind_prepared_startup(&prepared, candidate, op)
            .map_err(|reason| crate::native_boot::prepared::PreparationFailure {
                reason,
                evidence,
            })?;
        let attempt = crate::journal::NativeStartup {
            boot_id: prepared.intent.boot_id.clone(),
            config_revision: journal
                .get(op)
                .and_then(|entry| entry.admission.as_ref())
                .map_or(journal.config_revision, |a| a.commit_revision),
            filesystem_hiding,
            intent: Some(prepared.intent.clone()),
            repair_op: Some(op),
            completed: None,
        };
        *self.startup.borrow_mut() = Some(prepared);
        Ok(Some(attempt))
    }

    pub(crate) fn record_zygisk_revocation(&self, confirmed: bool) {
        self.selected.set(None);
        if let Some(handle) = &self.native {
            let mut boot = handle.lock().expect("native boot");
            boot.status.zygisk_targets = if confirmed {
                vpnhide_core_rpc::ZygiskTargets::Retired
            } else {
                vpnhide_core_rpc::ZygiskTargets::RetireFailed {
                    detail: "authorization revocation is unconfirmed".into(),
                }
            };
        }
    }

    pub(crate) fn bind_prepared_startup(
        &self,
        prepared: &crate::native_boot::prepared::Prepared,
        candidate: &CanonicalConfig,
        op: vpnhide_core_rpc::OperationId,
    ) -> Result<(), String> {
        *self.prepared_native.borrow_mut() = match prepared.selected() {
            Some(backend) => {
                let wire = match prepared.projected_wire() {
                    Some(wire) => wire.to_owned(),
                    None => crate::activation::project_native_wire(candidate, backend)
                        .map_err(|error| error.to_string())?,
                };
                let authorization = Self::authorization(prepared.environment(), backend, op, &wire)
                    .map_err(|e| e.to_string())?;
                Some(Ok(crate::journal::NativeIntent {
                    zygisk_authorization: authorization,
                    backend,
                    wire,
                    zygisk_module: (backend == vpnhide_core_rpc::NativeBackend::Zygisk)
                        .then(|| prepared.environment().module_dir(backend))
                        .flatten(),
                }))
            }
            None => None,
        };
        Ok(())
    }
    pub(crate) fn take_prepared_startup(&self) -> Option<crate::native_boot::prepared::Prepared> {
        self.startup.borrow_mut().take()
    }
    pub(crate) fn install_startup(&self, boot: crate::native_boot::NativeBoot) {
        *self.startup_result.borrow_mut() = Some(crate::journal::NativeStartupResult {
            status: boot.status.clone(),
            selection: boot.selection,
            rejection: None,
        });
        if let Some(handle) = &self.native {
            *handle.lock().expect("native boot") = boot;
        }
    }
    pub(crate) fn startup_rejected(&self, result: crate::journal::NativeStartupResult) {
        *self.startup_result.borrow_mut() = Some(result);
    }

    /// Freeze the actual recipient and UID-resolved wire before journaling Native
    /// intent. The runner then dispatches these exact bytes, even if packages change.
    pub fn native_intent(
        &self,
        candidate: &CanonicalConfig,
        op: vpnhide_core_rpc::OperationId,
    ) -> Option<crate::journal::NativeIntent> {
        if let Some(intent) = self.prepared_native.borrow().as_ref() {
            return intent.clone().ok();
        }
        let boot = self.native.as_ref()?.lock().expect("native boot");
        let backend = self
            .startup
            .borrow()
            .as_ref()
            .and_then(|p| p.selected())
            .or_else(|| boot.selected())
            .or_else(|| {
                boot.pending_authentication()
                    .then_some(vpnhide_core_rpc::NativeBackend::Kpm)
            })?;
        let wire = match &self.native_wire {
            Some((for_backend, wire)) if *for_backend == backend => Ok(wire.clone()),
            _ => crate::activation::project_native_wire(candidate, backend),
        };
        let intent = wire.and_then(|wire| {
            let authorization = Self::authorization(&boot.env, backend, op, &wire)?;
            Ok(crate::journal::NativeIntent {
                zygisk_authorization: authorization,
                backend,
                wire,
                zygisk_module: (backend == vpnhide_core_rpc::NativeBackend::Zygisk)
                    .then(|| boot.env.module_dir(backend))
                    .flatten(),
            })
        });
        *self.prepared_native.borrow_mut() = Some(intent.clone());
        intent.ok()
    }

    fn authorization(
        env: &crate::native_boot::NativeEnv,
        backend: vpnhide_core_rpc::NativeBackend,
        op: vpnhide_core_rpc::OperationId,
        wire: &str,
    ) -> Result<Option<crate::journal::ZygiskAuthorizationIntent>, crate::activation::ProjectionError>
    {
        Self::authorization_owned(env, backend, op, wire, 0)
    }
    fn authorization_owned(
        env: &crate::native_boot::NativeEnv,
        backend: vpnhide_core_rpc::NativeBackend,
        op: vpnhide_core_rpc::OperationId,
        wire: &str,
        uid: u32,
    ) -> Result<Option<crate::journal::ZygiskAuthorizationIntent>, crate::activation::ProjectionError>
    {
        use crate::activation::ProjectionError::Failed;
        if backend != vpnhide_core_rpc::NativeBackend::Zygisk {
            return Ok(None);
        }
        let path = env
            .module_dir(backend)
            .ok_or_else(|| Failed("missing Zygisk recipient".into()))?;
        crate::native_boot::prepared::validate_bundle_binding_owned(
            env.bundle_identity.as_ref(),
            uid,
        )
        .map_err(Failed)?;
        let target = crate::zygisk::ZygiskTarget::open(&path).map_err(Failed)?;
        if let Some(binding) = &env.bundle_identity
            && (binding.recipient().0 != path
                || binding.recipient().1 != Some(target.identity().map_err(Failed)?))
        {
            return Err(Failed(
                "Zygisk recipient differs from the frozen catalog generation".into(),
            ));
        }
        if !target.is_bundled().map_err(Failed)? {
            return Ok(None);
        }
        let boot_id = crate::native_boot::read_boot_id(&env.boot_id_path);
        let encoded = vpnhide_protocol::zygisk_activation::Authorization {
            boot_id: boot_id.clone(),
            generation: op.0,
            wire: wire.into(),
        };
        if encoded.encode().is_none() {
            return Err(Failed(
                "invalid boot/generation/policy authorization".into(),
            ));
        }
        Ok(Some(crate::journal::ZygiskAuthorizationIntent {
            boot_id,
            generation: op.0,
            directory_identity: target.identity().map_err(Failed)?,
        }))
    }

    pub fn take_ports_report(&self) -> Option<vpnhide_core_rpc::PortsFamilyReport> {
        self.ports_report.borrow_mut().take()
    }
}

impl PhaseRunner for RealPhaseRunner {
    fn run(&self, phase: ConfigPhase, candidate: &CanonicalConfig) -> PhaseOutcome {
        match phase {
            // Replacement runs only through its authenticated, source-bound
            // executor, never through a canonical edit's generic phase runner.
            ConfigPhase::Maintenance => PhaseOutcome::FailedKnown,
            ConfigPhase::Persist => match &self.config_path {
                Some(path) => {
                    if self.reset_config {
                        return match std::fs::remove_file(path) {
                            Ok(()) => match crate::config_file::sync_after_rename(
                                path.parent().unwrap_or_else(|| std::path::Path::new(".")),
                            ) {
                                Ok(()) => PhaseOutcome::Confirmed,
                                Err(_) => PhaseOutcome::Unknown,
                            },
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                PhaseOutcome::Confirmed
                            }
                            Err(_) => PhaseOutcome::FailedKnown,
                        };
                    }
                    // Best-effort fence: host sandboxes may lack /data/adb. A
                    // claim records inventory ownership; failure
                    // must not block Persist itself.
                    if let Err(e) = crate::ownership::claim(crate::ownership::OwnedResource::Config)
                    {
                        eprintln!("core: config ownership claim failed: {e}");
                    }
                    match config_file::write_atomic(path, candidate) {
                        Ok(()) => PhaseOutcome::Confirmed,
                        Err(error) if config_file::is_post_rename_error(&error) => {
                            PhaseOutcome::Unknown
                        }
                        Err(_) => PhaseOutcome::FailedKnown,
                    }
                }
                None => PhaseOutcome::Confirmed,
            },
            ConfigPhase::Native => {
                // Ordinary edits use the selected backend. Explicit recovery may
                // execute only the transition already prepared and journaled.
                if self.kmod_ctl_path.is_none() {
                    return PhaseOutcome::NotAttempted;
                }
                let Some(native) = &self.native else {
                    return PhaseOutcome::NotAttempted;
                };
                let mut boot = native.lock().expect("native boot");
                // JournalPhaseHook has already completed the shared attempt executor.
                let retried_authentication = self.startup_result.borrow().is_some();
                let Some(backend) = boot.selected() else {
                    return match &boot.status.outcome {
                        // Nothing native to configure: the phase is trivially satisfied.
                        vpnhide_core_rpc::NativeBootOutcome::NoBackend => PhaseOutcome::Confirmed,
                        vpnhide_core_rpc::NativeBootOutcome::LoadFailed { .. }
                            if retried_authentication =>
                        {
                            if self
                                .startup_result
                                .borrow()
                                .as_ref()
                                .is_some_and(|r| r.rejection.is_some())
                            {
                                PhaseOutcome::FailedKnown
                            } else {
                                PhaseOutcome::Unknown
                            }
                        }
                        other => {
                            // Scan/auth/list refusals stopped before load or
                            // config dispatch. Their observation can remain
                            // unavailable while this apply failed definitively.
                            crate::alog::info(&format!(
                                "native: no config delivered this boot: {other:?}"
                            ));
                            PhaseOutcome::FailedKnown
                        }
                    };
                };
                self.selected.set(Some(backend));
                let prepared = self.prepared_native.borrow();
                let projected = match (&*prepared, &self.native_wire) {
                    (Some(Ok(intent)), _) if intent.backend == backend => Ok(intent.wire.clone()),
                    (Some(Err(error)), _) => Err(error.clone()),
                    (_, Some((for_backend, wire))) if *for_backend == backend => Ok(wire.clone()),
                    _ => crate::activation::project_native_wire(candidate, backend),
                };
                match projected {
                    Ok(wire) => {
                        if let Err(e) = crate::ownership::claim_before_native(backend) {
                            eprintln!("core: native ownership claim failed: {e}");
                        }
                        let (outcome, result) = crate::activation::deliver_with_authorization(
                            &boot.env,
                            backend,
                            &wire,
                            prepared
                                .as_ref()
                                .and_then(|result| result.as_ref().ok())
                                .and_then(|intent| intent.zygisk_authorization.as_ref()),
                        );
                        boot.record_delivery(result);
                        outcome
                    }
                    // Refused whole: nothing reaches the backend, which keeps its
                    // previous policy. Never a truncated, partial target set.
                    Err(crate::activation::ProjectionError::Capacity(report)) => {
                        boot.record_capacity_exceeded(report);
                        PhaseOutcome::FailedKnown
                    }
                    Err(crate::activation::ProjectionError::Failed(error)) => {
                        boot.record_delivery(Err(format!("projection failed: {error}")));
                        PhaseOutcome::FailedKnown
                    }
                }
            }
            ConfigPhase::Ports => {
                if !self.ports_enabled {
                    return PhaseOutcome::NotAttempted;
                }
                let projection;
                let prepared = if let Some(ports) = &self.ports_projection {
                    Ok(ports)
                } else {
                    projection = crate::runtime::PortsProjection::resolve(candidate);
                    projection.as_ref()
                };
                let (outcome, report, detail, runtime) = crate::ports::apply_projection(prepared);
                self.ports_runtime.set(Some(runtime));
                crate::alog::info(&format!(
                    "ports: {:?} pass ipv4={:?} ipv6={:?} targets={}",
                    self.ports_source, report.ipv4, report.ipv6, report.target_count
                ));
                if let Some(native) = &self.native {
                    native.lock().expect("native boot").record_ports(
                        vpnhide_core_rpc::PortsStatus {
                            source: self.ports_source,
                            ipv4: report.ipv4,
                            ipv6: report.ipv6,
                            target_count: report.target_count,
                            netd_ready: self.ports_netd_ready,
                            detail,
                            at_ms: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis() as u64)
                                .unwrap_or(0),
                        },
                    );
                }
                *self.ports_report.borrow_mut() = Some(report);
                outcome
            }
            ConfigPhase::Secret | ConfigPhase::Cleanup => {
                let Some(paths) = &self.effect_paths else {
                    return PhaseOutcome::FailedKnown;
                };
                let Some((_, effect)) = self.effects.iter().find(|(p, _)| *p == phase) else {
                    return PhaseOutcome::NotAttempted;
                };
                let result = match effect {
                    vpnhide_core_rpc::RootEffect::DeleteLegacyConfig => {
                        let Some(plan) = &self.maintenance else {
                            return PhaseOutcome::FailedKnown;
                        };
                        match plan.execute(&paths.root) {
                            Ok(report) => {
                                let outcome = if report.durability_unknown {
                                    PhaseOutcome::Unknown
                                } else if report.confirmed() {
                                    PhaseOutcome::Confirmed
                                } else {
                                    PhaseOutcome::FailedKnown
                                };
                                *self.maintenance_report.borrow_mut() = Some(report);
                                return outcome;
                            }
                            Err(_) => return PhaseOutcome::FailedKnown,
                        }
                    }
                    vpnhide_core_rpc::RootEffect::SetSuperkey { superkey } => {
                        vpnhide_activator::set_session_superkey(Some(superkey.trim().to_owned()));
                        if self.remember_secret {
                            crate::effects::apply(paths, effect)
                        } else {
                            crate::effects::apply(
                                paths,
                                &vpnhide_core_rpc::RootEffect::ClearSuperkey,
                            )
                        }
                    }
                    vpnhide_core_rpc::RootEffect::ClearSuperkey
                    | vpnhide_core_rpc::RootEffect::FullReset => {
                        vpnhide_activator::set_session_superkey(None);
                        crate::effects::apply(paths, effect)
                    }
                };
                if result.is_err() {
                    return PhaseOutcome::Unknown;
                }
                PhaseOutcome::Confirmed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[test]
    fn managed_authority_uses_frozen_recipient_and_rechecks_files_before_admission() {
        let (_root, mut env) =
            crate::maintenance::zygisk_projection::tests::active_binding_fixture();
        let uid = unsafe { libc::geteuid() };
        let wire = "vpnhide 2 config\ndebug 0\nend 0\n";
        let authority = RealPhaseRunner::authorization_owned(
            &env,
            vpnhide_core_rpc::NativeBackend::Zygisk,
            vpnhide_core_rpc::OperationId(23),
            wire,
            uid,
        )
        .unwrap()
        .unwrap();
        let binding = env.bundle_identity.as_ref().unwrap();
        assert_eq!(Some(authority.directory_identity), binding.recipient().1);
        assert_ne!(Some(authority.directory_identity), binding.root_identity);
        assert_eq!(authority.generation, 23);
        assert!(
            !env.zygisk_module
                .as_ref()
                .unwrap()
                .join(vpnhide_protocol::zygisk_activation::FILE_NAME)
                .exists()
        );
        // A stale env default cannot redirect a frozen operation to the source.
        env.zygisk_module = Some(binding.root.clone());
        assert!(
            RealPhaseRunner::authorization_owned(
                &env,
                vpnhide_core_rpc::NativeBackend::Zygisk,
                vpnhide_core_rpc::OperationId(24),
                wire,
                uid
            )
            .is_err()
        );
        env.zygisk_module = Some(binding.recipient().0.to_owned());
        std::fs::write(
            env.zygisk_module
                .as_ref()
                .unwrap()
                .join("zygisk/armeabi-v7a.so"),
            b"changed",
        )
        .unwrap();
        assert!(
            RealPhaseRunner::authorization_owned(
                &env,
                vpnhide_core_rpc::NativeBackend::Zygisk,
                vpnhide_core_rpc::OperationId(25),
                wire,
                uid
            )
            .is_err()
        );
    }

    /// A runner that returns scripted outcomes per phase and records what it was asked to run
    /// — the core-side equivalent of the app tests driving `PhaseFinished(outcome)`.
    struct FakeRunner {
        outcomes: HashMap<ConfigPhase, PhaseOutcome>,
        ran: RefCell<Vec<ConfigPhase>>,
    }

    impl FakeRunner {
        fn new(pairs: &[(ConfigPhase, PhaseOutcome)]) -> Self {
            FakeRunner {
                outcomes: pairs.iter().copied().collect(),
                ran: RefCell::new(Vec::new()),
            }
        }
    }

    impl PhaseRunner for FakeRunner {
        fn run(&self, phase: ConfigPhase, _candidate: &CanonicalConfig) -> PhaseOutcome {
            self.ran.borrow_mut().push(phase);
            self.outcomes
                .get(&phase)
                .copied()
                .unwrap_or(PhaseOutcome::NotAttempted)
        }
    }

    fn record(out: &PlanOutcome, phase: ConfigPhase) -> PhaseOutcome {
        out.phases
            .iter()
            .find(|p| p.phase == phase)
            .unwrap()
            .outcome
    }

    #[test]
    fn single_persist_change_commits() {
        let runner = FakeRunner::new(&[(ConfigPhase::Persist, PhaseOutcome::Confirmed)]);
        let out = run_plan(
            &[ConfigPhase::Persist],
            &CanonicalConfig::default(),
            true,
            &runner,
        );
        assert_eq!(out.settled, PhaseOutcome::Confirmed);
        assert!(out.persisted);
        assert_eq!(*runner.ran.borrow(), vec![ConfigPhase::Persist]);
    }

    #[test]
    fn no_op_persist_does_not_write_or_commit() {
        // changed=false: Persist is trivially confirmed and the runner is never called.
        let runner = FakeRunner::new(&[(ConfigPhase::Persist, PhaseOutcome::FailedKnown)]);
        let out = run_plan(
            &[ConfigPhase::Persist],
            &CanonicalConfig::default(),
            false,
            &runner,
        );
        assert_eq!(out.settled, PhaseOutcome::Confirmed);
        assert!(!out.persisted);
        assert!(
            runner.ran.borrow().is_empty(),
            "no-op must not invoke the persist side effect"
        );
    }

    #[test]
    fn all_phases_confirmed_settles_confirmed() {
        let runner = FakeRunner::new(&[
            (ConfigPhase::Persist, PhaseOutcome::Confirmed),
            (ConfigPhase::Native, PhaseOutcome::Confirmed),
            (ConfigPhase::Ports, PhaseOutcome::Confirmed),
        ]);
        let plan = [
            ConfigPhase::Persist,
            ConfigPhase::Native,
            ConfigPhase::Ports,
        ];
        let out = run_plan(&plan, &CanonicalConfig::default(), true, &runner);
        assert_eq!(out.settled, PhaseOutcome::Confirmed);
        assert!(out.persisted);
    }

    #[test]
    fn known_native_failure_retains_persist_and_still_applies_ports() {
        // Persist confirmed, Native fails, and the independent Ports resource still applies.
        let runner = FakeRunner::new(&[
            (ConfigPhase::Persist, PhaseOutcome::Confirmed),
            (ConfigPhase::Native, PhaseOutcome::FailedKnown),
            (ConfigPhase::Ports, PhaseOutcome::Confirmed),
        ]);
        let plan = [
            ConfigPhase::Persist,
            ConfigPhase::Native,
            ConfigPhase::Ports,
        ];
        let out = run_plan(&plan, &CanonicalConfig::default(), true, &runner);
        assert_eq!(out.settled, PhaseOutcome::FailedKnown);
        assert!(
            out.persisted,
            "a persisted config survives a later phase failure"
        );
        assert_eq!(record(&out, ConfigPhase::Persist), PhaseOutcome::Confirmed);
        assert_eq!(record(&out, ConfigPhase::Native), PhaseOutcome::FailedKnown);
        assert_eq!(record(&out, ConfigPhase::Ports), PhaseOutcome::Confirmed);
        assert_eq!(
            *runner.ran.borrow(),
            vec![
                ConfigPhase::Persist,
                ConfigPhase::Native,
                ConfigPhase::Ports
            ]
        );
    }

    #[test]
    fn failed_persist_commits_nothing_and_skips_the_rest() {
        let runner = FakeRunner::new(&[
            (ConfigPhase::Persist, PhaseOutcome::FailedKnown),
            (ConfigPhase::Native, PhaseOutcome::Confirmed),
        ]);
        let plan = [ConfigPhase::Persist, ConfigPhase::Native];
        let out = run_plan(&plan, &CanonicalConfig::default(), true, &runner);
        assert_eq!(out.settled, PhaseOutcome::FailedKnown);
        assert!(!out.persisted);
        assert_eq!(
            record(&out, ConfigPhase::Native),
            PhaseOutcome::NotAttempted
        );
        assert_eq!(
            *runner.ran.borrow(),
            vec![ConfigPhase::Persist],
            "no dispatch after a failed persist"
        );
    }

    #[test]
    fn real_runner_persists_to_disk_and_reports_none_path_confirmed() {
        // No path: a confirmed no-op (host-test semantics).
        let none = RealPhaseRunner::new(None, None);
        assert_eq!(
            none.run(ConfigPhase::Persist, &CanonicalConfig::default()),
            PhaseOutcome::Confirmed,
        );
        // With a path: the file is written and the phase confirms.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vpnhide_config.json");
        let real = RealPhaseRunner::new(Some(path.clone()), None);
        assert_eq!(
            real.run(ConfigPhase::Persist, &CanonicalConfig::default()),
            PhaseOutcome::Confirmed,
        );
        assert!(path.exists());
        // A disabled backend phase is NotAttempted, not silently confirmed.
        assert_eq!(
            real.run(ConfigPhase::Native, &CanonicalConfig::default()),
            PhaseOutcome::NotAttempted,
        );
    }

    #[test]
    fn persist_then_ports_plan_includes_ports() {
        assert_eq!(
            plan_kind(PlanKind::PersistThenPorts),
            vec![ConfigPhase::Persist, ConfigPhase::Ports]
        );
        assert_eq!(
            plan_kind(PlanKind::PersistThenNativeThenPorts),
            vec![
                ConfigPhase::Persist,
                ConfigPhase::Native,
                ConfigPhase::Ports
            ]
        );
        assert_eq!(
            plan_kind(PlanKind::NativeThenPorts),
            vec![ConfigPhase::Native, ConfigPhase::Ports]
        );
    }

    #[test]
    fn real_runner_ports_disabled_is_not_attempted() {
        let runner = RealPhaseRunner::new_with_ports(None, None, false);
        assert_eq!(
            runner.run(ConfigPhase::Ports, &CanonicalConfig::default()),
            PhaseOutcome::NotAttempted
        );
        assert!(runner.take_ports_report().is_none());
    }
}
