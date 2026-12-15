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
    pub policy: ApplyState<NativePolicyId>,
    pub delivery: Option<crate::NativeDeliveryView>,
    pub zygisk_lifecycle: Option<crate::ZygiskLifecycle>,
    pub zygisk_revocation: Option<crate::ZygiskRevocationStatus>,
}

impl crate::NativeObservation {
    pub fn current(&self) -> Option<crate::NativeBackend> {
        (self.observed_freshness == crate::ObservationFreshness::Current && !self.runtime_conflict)
            .then_some(self.active)
            .flatten()
    }
}

impl NativeRuntime {
    pub fn selected(&self) -> Option<crate::NativeBackend> {
        use crate::NativeBootOutcome::*;
        match &self.boot.as_ref()?.outcome {
            Selected { backend, .. }
            | DeliveryFailed { backend, .. }
            | CapacityExceeded { backend, .. } => Some(*backend),
            Conflict { .. }
            | AwaitingAuthentication { .. }
            | KpmUnverifiable { .. }
            | KpmIncompatible { .. }
            | UnsupportedKernel { .. }
            | MissingArtifact { .. }
            | LoadFailed { .. }
            | ForeignOwner { .. }
            | NoBackend
            | Unknown { .. } => None,
        }
    }

    pub fn applied(&self) -> Option<crate::NativeBackend> {
        match self.policy {
            ApplyState::Applied(id) | ApplyState::RestartRequired { policy: id, .. }
                if Some(id.backend) == self.selected() && !self.observation.runtime_conflict =>
            {
                Some(id.backend)
            }
            _ => None,
        }
    }

    pub fn invalidate(&mut self, policy: ApplyState<NativePolicyId>) {
        self.policy = policy;
        self.delivery = None;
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
        self.ports.applying() || self.native.policy == ApplyState::Applying
    }

    pub fn errors(&self) -> [Option<ApplyError>; 3] {
        [
            self.native.policy.error(),
            self.ports.ipv4.error(),
            self.ports.ipv6.error(),
        ]
    }
}
