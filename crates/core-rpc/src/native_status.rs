//! Core-owned native read model. Availability, selection, delivery and observed
//! hook installation are separate; none constitutes a measured protection PASS.
use crate::{
    ApplyState, CanonicalConfig, ConfigPhase, NativeBackend, ObservationFreshness, OperationId,
    RestartScope, StateSnapshot,
};
use serde::{Deserialize, Serialize};
use vpnhide_native_policy::{NativeSelection, NativeSelectionDetail};
use vpnhide_protocol::hook_ids::{Hook, StatusError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeImplementationSource {
    Builtin,
    Bundled,
    Legacy,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeImplementation {
    pub backend: NativeBackend,
    pub source: NativeImplementationSource,
    pub manifest_sha256: Option<String>,
    pub source_commit: Option<String>,
    pub payload_sha256: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeAttemptDisposition {
    Pending,
    Selected,
    RejectedNoEffect,
    Refused,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeAttemptView {
    pub boot_id: String,
    pub config_revision: u64,
    pub operation: Option<OperationId>,
    pub implementation: Option<NativeImplementation>,
    pub disposition: NativeAttemptDisposition,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeDeliveryView {
    pub backend: Option<NativeBackend>,
    pub id: crate::DeliveryId,
    pub config_revision: u64,
    /// Present only for a live attempt with a known wire.
    pub wire_sha256: Option<String>,
    pub detail: Option<crate::NativeDeliveryDetail>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRuntimeStatus {
    pub backend: NativeBackend,
    pub kernel_version: u32,
    pub installed_hooks: u32,
    pub status_error: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeSetupHealth {
    #[default]
    Unavailable,
    NoSelection,
    AwaitingRuntime,
    RuntimeConflict,
    DeliveryPending,
    DeliveryFailed,
    DeliveryUnknown,
    PolicyUnknown,
    PartialHooks,
    BackendError,
    /// Installation/delivery setup only; diagnostic HookHealth is independent.
    SetupReady,
    KpmInventoryUnavailable,
    ZygiskUnconfirmed,
    KpmManagementUnavailable,
    WaitingForPackages,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeFilesystemSetup {
    #[default]
    Unavailable,
    Unknown,
    Disabled,
    Enabled,
    PendingEnable,
    PendingDisable,
    SetupError,
}
/// Derived for display. This projection is never part of a persisted
/// record or the worker's mutable publication.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NativeReadModel {
    pub boot: Option<crate::NativeBootStatus>,
    pub selected: Option<NativeImplementation>,
    pub applied: Option<NativeBackend>,
    pub observed: Option<NativeBackend>,
    /// The shared projection selects this for display independently of installation order.
    pub displayed: Option<NativeImplementation>,
    pub observation: ObservationFreshness,
    pub runtime: Option<NativeRuntimeStatus>,
    pub observation_error: Option<String>,
    pub kpm_observation_error: Option<String>,
    pub attempts: Vec<NativeAttemptView>,
    pub delivery: Option<NativeDeliveryView>,
    pub policy: ApplyState<crate::NativePolicyId>,
    /// Desired supported policy, independent of which hooks happened to install.
    pub required_hooks: Option<u32>,
    pub installed_hooks: Option<u32>,
    pub missing_hooks: Option<u32>,
    pub setup: NativeSetupHealth,
    pub filesystem: NativeFilesystemSetup,
    /// Standalone legacy artifacts only; bundled alternatives are not conflicts.
    pub legacy_installed: Vec<NativeBackend>,
}

pub fn desired_hooks(config: &CanonicalConfig, backend: NativeBackend) -> u32 {
    let selections = config
        .apps
        .iter()
        .map(|(package, app)| {
            (
                package.clone(),
                NativeSelection::Detailed(NativeSelectionDetail {
                    enabled: app.native.enabled,
                    kernel: app.native.kernel.clone(),
                    zygisk: app.native.zygisk.clone(),
                }),
            )
        })
        .collect();
    vpnhide_native_policy::required_hooks(
        &selections,
        backend,
        config
            .settings
            .optional_features
            .contains(crate::config_edit::FILESYSTEM_FEATURE),
    )
}
fn unknown_source(backend: NativeBackend) -> NativeImplementation {
    NativeImplementation {
        backend,
        source: if backend == NativeBackend::Builtin {
            NativeImplementationSource::Builtin
        } else {
            NativeImplementationSource::Unknown
        },
        manifest_sha256: None,
        source_commit: None,
        payload_sha256: None,
    }
}
fn source_for(snapshot: &StateSnapshot, backend: NativeBackend) -> NativeImplementation {
    let boot_id = snapshot
        .runtime
        .native
        .boot
        .as_ref()
        .map(|boot| boot.boot_id.as_str());
    snapshot
        .runtime
        .native
        .attempts
        .iter()
        .rev()
        .filter(|attempt| Some(attempt.boot_id.as_str()) == boot_id)
        .filter(|attempt| attempt.disposition == NativeAttemptDisposition::Selected)
        .filter_map(|attempt| attempt.implementation.as_ref())
        .find(|source| source.backend == backend)
        .cloned()
        .unwrap_or_else(|| unknown_source(backend))
}
/// New processes read the confirmed policy at startup. A census of older
/// processes is neither available nor required to finish setup.
fn zygisk_setup(native: &crate::NativeRuntime) -> NativeSetupHealth {
    use crate::ZygiskPublication as P;
    use NativeSetupHealth as H;
    match native
        .zygisk_lifecycle
        .as_ref()
        .map(|state| state.publication)
    {
        Some(P::Matching) => H::SetupReady,
        Some(P::NotObserved) => H::DeliveryPending,
        None | Some(P::Absent | P::Different | P::Unknown | P::PriorBoot) => H::DeliveryUnknown,
    }
}

/// Explain only an unsuccessful selection from this boot. A missing callback
/// cannot identify which provider is installed or why it failed.
fn startup_issue(snapshot: &StateSnapshot) -> NativeSetupHealth {
    use crate::{
        BackendChoiceStage, BackendPreference, NativeBootOutcome, NativeSelectionDecision,
        ObservedOwner,
    };
    use NativeSetupHealth as H;
    let native = &snapshot.runtime.native;
    let (Some(boot), Some(choice)) = (&native.boot, &snapshot.backend_choice) else {
        return H::NoSelection;
    };
    if !matches!(
        boot.outcome,
        NativeBootOutcome::Unknown { .. } | NativeBootOutcome::NoBackend
    ) || choice.stage(native) != BackendChoiceStage::Unverified
        || choice.migration_offer.is_some()
        || snapshot.mutation_held
    {
        return H::NoSelection;
    }
    let decision = boot
        .selection_evidence
        .as_ref()
        .filter(|e| e.boot_id == boot.boot_id)
        .map(|e| &e.decision);
    match decision {
        Some(NativeSelectionDecision::NoEligibleCandidate)
            if matches!(
                choice.desired,
                BackendPreference::Auto | BackendPreference::Kpm
            ) && native.observation.owner == ObservedOwner::Absent
                && native.observation.kpm_inventory_only =>
        {
            H::KpmManagementUnavailable
        }
        Some(NativeSelectionDecision::NoEligibleCandidate)
            if choice.desired == BackendPreference::Zygisk =>
        {
            H::ZygiskUnconfirmed
        }
        Some(NativeSelectionDecision::BlockedOwnership)
            if native.observation.owner == ObservedOwner::KpmUnavailable
                && native.observation.installed.is_empty()
                && boot.obsolete_modules.is_empty() =>
        {
            H::KpmInventoryUnavailable
        }
        _ => H::NoSelection,
    }
}

fn setup(snapshot: &StateSnapshot, view: &NativeReadModel) -> NativeSetupHealth {
    use crate::{InactiveReason, NativeState, ObservationProblem};
    use NativeSetupHealth as H;
    let receiver = match snapshot.runtime.native.state() {
        NativeState::Unknown(ObservationProblem::Startup) | NativeState::Running(_)
            if view.policy == ApplyState::Unavailable(crate::ApplyError::PackageInventory) =>
        {
            return H::WaitingForPackages;
        }
        NativeState::Running(receiver) => receiver,
        NativeState::Conflict(_) => return H::RuntimeConflict,
        NativeState::Starting(_) => return H::DeliveryPending,
        NativeState::Initializing => return H::Unavailable,
        NativeState::Unknown(ObservationProblem::Runtime)
        | NativeState::Inactive(InactiveReason::ReceiverLost) => return H::AwaitingRuntime,
        NativeState::Inactive(InactiveReason::AuthorizationRetired)
        | NativeState::Unknown(ObservationProblem::Authorization) => return H::DeliveryUnknown,
        NativeState::Unknown(ObservationProblem::Startup)
        | NativeState::Inactive(InactiveReason::NoBackend) => return startup_issue(snapshot),
        NativeState::Unknown(ObservationProblem::Kpm)
        | NativeState::Inactive(InactiveReason::AuthenticationRequired) => {
            return H::KpmInventoryUnavailable;
        }
        NativeState::Failed(_) => {
            return H::NoSelection;
        }
    };
    let selected = receiver.implementation.backend;
    match receiver.policy {
        ApplyState::Applying => return H::DeliveryPending,
        ApplyState::Failed(_) => return H::DeliveryFailed,
        ApplyState::Applied(id) | ApplyState::RestartRequired { policy: id, .. }
            if id.backend == selected => {}
        _ => return H::DeliveryUnknown,
    }
    if snapshot.mutation_held && snapshot.held_resources.contains(&ConfigPhase::Native) {
        return H::DeliveryUnknown;
    }
    if view.applied != Some(selected) {
        return H::DeliveryUnknown;
    }
    if selected == NativeBackend::Zygisk {
        return zygisk_setup(&snapshot.runtime.native);
    }
    if view.observation != ObservationFreshness::Current || view.runtime.is_none() {
        return H::AwaitingRuntime;
    }
    let Some(missing) = view.missing_hooks else {
        return H::PolicyUnknown;
    };
    if missing != 0
        || view
            .runtime
            .as_ref()
            .is_some_and(|status| status.status_error == StatusError::PartialHooks as u32)
    {
        return H::PartialHooks;
    }
    if view
        .runtime
        .as_ref()
        .is_some_and(|status| status.status_error != 0)
    {
        return H::BackendError;
    }
    H::SetupReady
}
/// The restart decision runs on policy or observation updates. Read only
/// the relevant facts. Do not copy the history or project every app's hooks.
fn filesystem(snapshot: &StateSnapshot) -> NativeFilesystemSetup {
    use NativeFilesystemSetup as F;
    let native = &snapshot.runtime.native;
    let observation = &native.observation;
    let current = observation.current();
    let Some(backend) = native.selected().or(current) else {
        return F::Unavailable;
    };
    if native.applied() != Some(backend)
        || (snapshot.mutation_held && snapshot.held_resources.contains(&ConfigPhase::Native))
        || current.is_some_and(|other| other != backend)
        || (backend != NativeBackend::Zygisk && current != Some(backend))
    {
        return F::Unknown;
    }
    let Some(config) = &snapshot.config else {
        return F::Unknown;
    };
    let desired = config
        .settings
        .optional_features
        .contains(crate::config_edit::FILESYSTEM_FEATURE);
    if backend == NativeBackend::Zygisk {
        return match zygisk_setup(native) {
            NativeSetupHealth::SetupReady if desired => F::Enabled,
            NativeSetupHealth::SetupReady => F::Disabled,
            _ => F::Unknown,
        };
    }
    let Some(installed) = observation
        .status()
        .filter(|status| status.backend == backend)
        .map(|status| status.installed_hooks & Hook::FilesystemIfacePaths.bit() != 0)
    else {
        return F::Unknown;
    };
    // Builtin gates this feature in each delivered UID mask. Keeping registered
    // filesystem hooks is not an outstanding unload or reboot requirement.
    if backend == NativeBackend::Builtin && !desired {
        return F::Disabled;
    }
    match (desired, installed) {
        (true, true) => F::Enabled,
        (false, true) => F::PendingDisable,
        (false, false) => F::Disabled,
        (true, false) => {
            let requested = native
                .receiver()
                .and_then(|r| r.implementation.filesystem_hiding);
            if backend == NativeBackend::Builtin || requested == Some(true) {
                F::SetupError
            } else if requested == Some(false) {
                F::PendingEnable
            } else {
                F::Unknown
            }
        }
    }
}

impl crate::StateSnapshot {
    /// A projection at the consumption boundary. No writer updates a second
    /// copy of the selected family, installed hooks or delivery outcome.
    pub fn native_view(&self) -> NativeReadModel {
        let native = &self.runtime.native;
        let obs = &native.observation;
        let mut view = NativeReadModel {
            boot: native.boot.clone(),
            selected: native.selected().map(|backend| source_for(self, backend)),
            applied: native.applied(),
            observation: obs.freshness(),
            observed: obs.current(),
            observation_error: obs.error().map(str::to_owned),
            kpm_observation_error: obs.kpm_observation_error.clone(),
            attempts: native.attempts.clone(),
            delivery: native.delivery(),
            policy: native.policy(),
            legacy_installed: obs.installed.clone(),
            ..Default::default()
        };
        view.runtime = obs.status().cloned();
        view.displayed = view
            .selected
            .clone()
            .or_else(|| view.observed.map(unknown_source));
        let current = view.runtime.as_ref().filter(|status| {
            view.displayed
                .as_ref()
                .is_some_and(|source| source.backend == status.backend)
        });
        view.required_hooks =
            self.config
                .as_ref()
                .zip(view.displayed.as_ref())
                .map(|(config, source)| {
                    let gated =
                        current.map_or(0, |s| s.backend.kernel_gated_hooks(s.kernel_version));
                    desired_hooks(config, source.backend) & !gated
                });
        view.installed_hooks = current.map(|status| status.installed_hooks);
        view.missing_hooks = view
            .required_hooks
            .zip(view.installed_hooks)
            .map(|(required, installed)| required & !installed);
        view.setup = setup(self, &view);
        view.filesystem = filesystem(self);
        view
    }

    pub fn refresh_restart_scope(&mut self) {
        if let ApplyState::Applied(policy) | ApplyState::RestartRequired { policy, .. } =
            self.runtime.native.policy()
        {
            let state = match (policy.backend, filesystem(self)) {
                (NativeBackend::Zygisk, _) => ApplyState::RestartRequired {
                    policy,
                    scope: RestartScope::TargetApplications,
                },
                (
                    _,
                    NativeFilesystemSetup::PendingEnable | NativeFilesystemSetup::PendingDisable,
                ) => ApplyState::RestartRequired {
                    policy,
                    scope: RestartScope::Device,
                },
                _ => ApplyState::Applied(policy),
            };
            if let Some(receiver) = self.runtime.native.receiver_mut() {
                receiver.policy = state;
            }
        }
    }
}
