//! Current delivery within one worker epoch. No command or config revision is
//! part of a policy's identity. Each receiver has its own application state.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runtime {
    pub native: NativeRuntime,
    pub ports: PortsRuntime,
}

/// Independent sources for one Native runtime. Observation never changes
/// the selected family. Applied identity comes only from the current policy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeRuntime {
    pub boot: Option<crate::NativeBootStatus>,
    pub observation: crate::NativeObservation,
    pub attempts: Vec<crate::NativeAttemptView>,
    /// Only a verified activation can bind a recipient. Directory inventory
    /// and historical boot reports cannot authorize a policy write.
    pub binding: NativeBinding,
    pub zygisk_lifecycle: Option<crate::ZygiskLifecycle>,
    pub zygisk_revocation: Option<crate::ZygiskRevocationStatus>,
}

impl crate::NativeBootStatus {
    pub fn pending_authentication(&self) -> bool {
        matches!(
            self.outcome,
            crate::NativeBootOutcome::AwaitingAuthentication { .. }
                | crate::NativeBootOutcome::KpmUnverifiable { .. }
        )
    }
}

impl crate::NativeObservation {
    pub fn current(&self) -> Option<crate::NativeBackend> {
        use crate::ObservedOwner::*;
        match &self.owner {
            Live(status) => Some(status.backend),
            KpmWithoutTelemetry => Some(crate::NativeBackend::Kpm),
            Never | Absent | KernelUnavailable(_) | KpmUnavailable | Conflict => None,
        }
    }

    pub fn status(&self) -> Option<&crate::NativeRuntimeStatus> {
        match &self.owner {
            crate::ObservedOwner::Live(status) => Some(status),
            _ => None,
        }
    }

    pub fn freshness(&self) -> crate::ObservationFreshness {
        use crate::{ObservationFreshness as F, ObservedOwner::*};
        match self.owner {
            Never => F::Never,
            Live(_) | KpmWithoutTelemetry | Absent => F::Current,
            KernelUnavailable(_) | KpmUnavailable | Conflict => F::Unknown,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match &self.owner {
            crate::ObservedOwner::KernelUnavailable(reason) => Some(reason),
            crate::ObservedOwner::Conflict => Some("conflicting kernel and KPM identities"),
            _ => None,
        }
    }

    pub fn conflict(&self) -> bool {
        matches!(self.owner, crate::ObservedOwner::Conflict)
    }
}

/// A request may be pending before an owner is available. These states can
/// describe that wait but cannot carry a successful policy identity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeBinding {
    #[default]
    Unbound,
    Applying,
    Unavailable(ApplyError),
    Starting(crate::NativeBackend),
    Running(Box<ActiveBackend>),
}

/// Current state is a view of one verified binding and the latest observation.
/// It cannot be edited or serialized independently of those facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeState<'a> {
    Initializing,
    Inactive(InactiveReason),
    Starting(crate::NativeBackend),
    Running(&'a ActiveBackend),
    Failed(BackendFailure),
    Conflict(BackendConflict),
    Unknown(ObservationProblem),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InactiveReason {
    NoBackend,
    AuthenticationRequired,
    ReceiverLost,
    AuthorizationRetired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendFailure {
    IncompatibleKpm,
    UnsupportedKernel,
    MissingArtifact,
    LoadFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendConflict {
    MultipleOwners,
    UnexpectedOwner(crate::NativeBackend),
    ForeignOwner(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationProblem {
    Startup,
    Kpm,
    Runtime,
    Authorization,
}

/// The exact decision made by the activation executor. A persisted copy
/// is evidence for revalidation, never a live activation on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeSelection {
    pub backend: crate::NativeBackend,
    pub mode: crate::SelectionMode,
    pub filesystem_hiding: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveBackend {
    pub implementation: NativeSelection,
    pub policy: ApplyState<NativePolicyId>,
    pub attempt: Option<DeliveryAttempt>,
}

impl ActiveBackend {
    pub fn new(implementation: NativeSelection) -> Self {
        Self {
            implementation,
            policy: ApplyState::Unknown,
            attempt: None,
        }
    }
}

/// Correlate samples within a worker epoch. A direct dispatch never creates
/// a journal identity, even when it sends identical bytes at the same revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeliveryId {
    Direct(u64),
    Command(crate::OperationId),
}

/// Correlation metadata for debug and statistics. The outcome and any
/// successful policy identity come from the recipient, never from this tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryAttempt {
    pub id: DeliveryId,
    pub config_revision: u64,
    pub unsuccessful_request: Option<NativePolicyId>,
    pub detail: Option<NativeDeliveryDetail>,
}

/// Additional context belongs to a single attempt. The policy state owns
/// the reason and is sufficient for decisions even if the detail is absent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeDeliveryDetail {
    Capacity(crate::NativeCapacityReport),
    Message(String),
}

impl NativeRuntime {
    pub fn state(&self) -> NativeState<'_> {
        use crate::{
            NativeBackend, NativeBootOutcome as Boot, ObservationFreshness, ZygiskTargets,
        };
        use NativeState::*;
        if self.observation.conflict() {
            return Conflict(BackendConflict::MultipleOwners);
        }
        if let NativeBinding::Starting(backend) = self.binding {
            return Starting(backend);
        }
        if let Some(owner) = self.receiver() {
            let backend = owner.implementation.backend;
            if let Some(observed) = self.observation.current()
                && observed != backend
            {
                return Conflict(BackendConflict::UnexpectedOwner(observed));
            }
            if backend == NativeBackend::Zygisk {
                match self.boot.as_ref().map(|b| &b.zygisk_targets) {
                    Some(ZygiskTargets::Retired) => {
                        return Inactive(InactiveReason::AuthorizationRetired);
                    }
                    Some(ZygiskTargets::RetireFailed { .. }) => {
                        return Unknown(ObservationProblem::Authorization);
                    }
                    _ => {}
                }
            } else {
                match self.observation.freshness() {
                    ObservationFreshness::Current if self.observation.current().is_none() => {
                        return Inactive(InactiveReason::ReceiverLost);
                    }
                    ObservationFreshness::Unknown => return Unknown(ObservationProblem::Runtime),
                    _ => {}
                }
            }
            return Running(owner);
        }
        match self.boot.as_ref().map(|boot| &boot.outcome) {
            None => Initializing,
            Some(Boot::NoBackend) => Inactive(InactiveReason::NoBackend),
            Some(Boot::AwaitingAuthentication { .. }) => {
                Inactive(InactiveReason::AuthenticationRequired)
            }
            Some(Boot::KpmIncompatible { .. }) => Failed(BackendFailure::IncompatibleKpm),
            Some(Boot::UnsupportedKernel { .. }) => Failed(BackendFailure::UnsupportedKernel),
            Some(Boot::MissingArtifact { .. }) => Failed(BackendFailure::MissingArtifact),
            Some(Boot::LoadFailed { .. }) => Failed(BackendFailure::LoadFailed),
            Some(Boot::Conflict { .. }) => Conflict(BackendConflict::MultipleOwners),
            Some(Boot::ForeignOwner { id }) => Conflict(BackendConflict::ForeignOwner(*id)),
            Some(Boot::KpmUnverifiable { .. }) => Unknown(ObservationProblem::Kpm),
            // A report alone never creates an executor, including a previous
            // worker's successful selection and any later delivery detail.
            Some(Boot::Unknown { .. } | Boot::Selected { .. }) => {
                Unknown(ObservationProblem::Startup)
            }
        }
    }

    /// Identify the endpoint whose replacement requires reconciliation.
    /// A known kernel write refusal belongs to that endpoint as well. A
    /// missing reply or an unissued request cannot authorize a replay.
    pub fn watched_request(&self) -> Option<NativePolicyId> {
        match self.policy() {
            ApplyState::Applied(id) | ApplyState::RestartRequired { policy: id, .. } => Some(id),
            ApplyState::Failed(ApplyError::NativeRejected) => self
                .receiver()?
                .attempt
                .as_ref()?
                .unsuccessful_request
                .filter(|id| id.backend != crate::NativeBackend::Zygisk),
            _ => None,
        }
    }

    /// Losing a recipient withdraws its proof at the same publication
    /// boundary. Rediscovering the same family cannot resurrect that proof.
    pub fn observe(&mut self, observation: crate::NativeObservation) -> bool {
        if self.observation == observation {
            return false;
        }
        self.observation = observation;
        if self.watched_request().is_some() {
            match self.state() {
                NativeState::Conflict(_) => {
                    self.invalidate(ApplyState::Unavailable(ApplyError::NativeConflict))
                }
                NativeState::Inactive(InactiveReason::ReceiverLost) => {
                    self.invalidate(ApplyState::Unavailable(ApplyError::ReceiverChanged))
                }
                _ => {}
            }
        }
        true
    }

    pub fn bind(&mut self, selection: Option<NativeSelection>) {
        self.binding = match selection {
            Some(selection) => NativeBinding::Running(Box::new(ActiveBackend::new(selection))),
            None => NativeBinding::Unbound,
        };
    }

    pub fn receiver(&self) -> Option<&ActiveBackend> {
        match &self.binding {
            NativeBinding::Running(owner) => Some(owner),
            _ => None,
        }
    }

    pub fn receiver_mut(&mut self) -> Option<&mut ActiveBackend> {
        match &mut self.binding {
            NativeBinding::Running(owner) => Some(owner),
            _ => None,
        }
    }

    pub fn selected(&self) -> Option<crate::NativeBackend> {
        self.receiver().map(|r| r.implementation.backend)
    }

    pub fn policy(&self) -> ApplyState<NativePolicyId> {
        match &self.binding {
            NativeBinding::Unbound => ApplyState::Unknown,
            NativeBinding::Applying | NativeBinding::Starting(_) => ApplyState::Applying,
            NativeBinding::Unavailable(reason) => ApplyState::Unavailable(*reason),
            NativeBinding::Running(receiver) => receiver.policy,
        }
    }

    /// Revocation withdraws any current publication for this grant. It says
    /// nothing about code already loaded by an existing process.
    pub fn withdraw_revoked_delivery(&mut self) {
        if self.selected() != Some(crate::NativeBackend::Zygisk) {
            return;
        }
        if let Some(boot) = &mut self.boot {
            if self.zygisk_revocation.as_ref().is_some_and(|r| {
                !r.pending()
                    && self
                        .zygisk_lifecycle
                        .as_ref()
                        .is_some_and(|l| l.expected == r.authorization)
            }) {
                boot.zygisk_targets = crate::ZygiskTargets::Retired;
            }
            if matches!(
                boot.zygisk_targets,
                crate::ZygiskTargets::Retired | crate::ZygiskTargets::RetireFailed { .. }
            ) {
                self.invalidate(ApplyState::Unknown);
            }
        }
    }

    pub fn applied(&self) -> Option<crate::NativeBackend> {
        match self.policy() {
            ApplyState::Applied(id) | ApplyState::RestartRequired { policy: id, .. }
                if Some(id.backend) == self.selected()
                    && matches!(
                        self.state(),
                        NativeState::Running(_) | NativeState::Unknown(ObservationProblem::Runtime)
                    ) =>
            {
                Some(id.backend)
            }
            _ => None,
        }
    }

    pub fn invalidate(&mut self, policy: ApplyState<NativePolicyId>) {
        if let Some(owner) = self.receiver_mut() {
            owner.policy = policy;
            owner.attempt = None;
        } else {
            self.binding = match policy {
                ApplyState::Unknown => NativeBinding::Unbound,
                ApplyState::Applying => NativeBinding::Applying,
                ApplyState::Unavailable(e) | ApplyState::Failed(e) | ApplyState::Uncertain(e) => {
                    NativeBinding::Unavailable(e)
                }
                ApplyState::Applied(_) | ApplyState::RestartRequired { .. } => {
                    NativeBinding::Unavailable(ApplyError::ReceiverChanged)
                }
            };
        }
    }

    pub fn record_delivery(
        &mut self,
        policy: ApplyState<NativePolicyId>,
        id: DeliveryId,
        config_revision: u64,
        request: Option<NativePolicyId>,
        detail: Option<NativeDeliveryDetail>,
    ) {
        let Some(owner) = self.receiver_mut() else {
            return;
        };
        let backend = owner.implementation.backend;
        let wrong_confirmation = matches!(policy, ApplyState::Applied(id) | ApplyState::RestartRequired{policy:id,..}
            if id.backend != backend || request.is_some_and(|requested| requested != id));
        if wrong_confirmation || request.is_some_and(|id| id.backend != backend) {
            self.invalidate(ApplyState::Unavailable(ApplyError::ReceiverChanged));
            return;
        }
        owner.policy = policy;
        owner.attempt = Some(DeliveryAttempt {
            id,
            config_revision,
            detail: policy.error().and(detail),
            unsuccessful_request: match policy {
                ApplyState::Applied(_) | ApplyState::RestartRequired { .. } => None,
                _ => request,
            },
        });
    }

    pub fn delivery(&self) -> Option<crate::NativeDeliveryView> {
        let owner = self.receiver()?;
        let attempt = owner.attempt.as_ref()?;
        let policy = match owner.policy {
            ApplyState::Applied(p) | ApplyState::RestartRequired { policy: p, .. } => Some(p),
            ApplyState::Unknown => return None,
            _ => attempt.unsuccessful_request,
        };
        Some(crate::NativeDeliveryView {
            backend: policy.map(|p| p.backend),
            id: attempt.id,
            detail: attempt.detail.clone(),
            config_revision: attempt.config_revision,
            wire_sha256: policy.map(|p| {
                use std::fmt::Write;
                p.wire
                    .iter()
                    .fold(String::with_capacity(64), |mut s, byte| {
                        write!(&mut s, "{byte:02x}").expect("write to string");
                        s
                    })
            }),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativePolicyId {
    pub backend: crate::NativeBackend,
    pub receiver: Option<(u64, u64)>,
    pub wire: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestartScope {
    Device,
    TargetApplications,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortsRuntime {
    pub ipv4: ApplyState<PortsPolicyId>,
    pub ipv6: ApplyState<PortsPolicyId>,
    /// Context for the most recent attempt. The two family states are the
    /// only source of delivery outcomes.
    pub last_attempt: Option<PortsAttempt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortsAttempt {
    pub source: crate::PortsSource,
    pub target_count: u32,
    pub netd_ready: Option<bool>,
    pub detail: String,
    pub at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortsPolicyId {
    /// SHA256 of this family's resolved rules, including the actual UIDs.
    pub rules: [u8; 32],
    /// An observed netd socket replacement invalidates both families.
    pub netd: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyState<P> {
    #[default]
    Unknown,
    Applying,
    Applied(P),
    RestartRequired {
        policy: P,
        scope: RestartScope,
    },
    Unavailable(ApplyError),
    Failed(ApplyError),
    Uncertain(ApplyError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyError {
    PackageInventory,
    Projection,
    Maintenance,
    DispatchCancelled,
    FirewallRejected,
    FirewallOutcomeUnknown,
    ReceiverChanged,
    RulesLost,
    NativeUnavailable,
    NativeConflict,
    NativeRejected,
    NativeCapacityExceeded,
    NativeOutcomeUnknown,
    DeliveryDisabled,
}

impl<P: PartialEq> ApplyState<P> {
    pub fn matches(&self, desired: &P) -> bool {
        matches!(self, Self::Applied(current) | Self::RestartRequired { policy: current, .. } if current == desired)
    }

    pub fn error(&self) -> Option<ApplyError> {
        match self {
            Self::Failed(e) | Self::Unavailable(e) | Self::Uncertain(e) => Some(*e),
            Self::Unknown | Self::Applying | Self::Applied(_) | Self::RestartRequired { .. } => {
                None
            }
        }
    }
}

impl PortsRuntime {
    pub fn both(state: ApplyState<PortsPolicyId>) -> Self {
        Self {
            ipv4: state,
            ipv6: state,
            last_attempt: None,
        }
    }

    pub fn waiting_for_packages(&self) -> bool {
        [self.ipv4, self.ipv6].contains(&ApplyState::Unavailable(ApplyError::PackageInventory))
    }

    pub fn applying(&self) -> bool {
        [self.ipv4, self.ipv6].contains(&ApplyState::Applying)
    }
}

impl Runtime {
    pub fn applying(&self) -> bool {
        self.ports.applying() || self.native.policy() == ApplyState::Applying
    }

    pub fn errors(&self) -> [Option<ApplyError>; 3] {
        [
            self.native.policy().error(),
            self.ports.ipv4.error(),
            self.ports.ipv6.error(),
        ]
    }
}
