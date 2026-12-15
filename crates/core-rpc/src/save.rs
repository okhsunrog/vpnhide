//! Ordinary field edits return the current result directly. No receipt lookup.
use crate::{ApplyState, BaseRef, ConfigEdit, NativePolicyId, PortsRuntime, SubmitError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveRequest {
    pub epoch: u64,
    pub base: BaseRef,
    pub edit: ConfigEdit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveError {
    Refused(SubmitError),
    StorageUnavailable,
    PersistenceUncertain,
}

impl From<SubmitError> for SaveError {
    fn from(value: SubmitError) -> Self {
        Self::Refused(value)
    }
}

/// Ok means the requested settings are durable, even if delivery did not finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveResult {
    pub revision: u64,
    /// This request committed new settings. A reapply can deliver policy
    /// without writing settings, even when the caller supplied an edit.
    pub settings_changed: bool,
    /// None means the policy was unaffected.
    pub native: Option<ApplyState<NativePolicyId>>,
    pub ports: Option<PortsRuntime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconcileAction {
    Repair,
    PrepareSelfTargets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileRequest {
    pub epoch: u64,
    pub base: BaseRef,
    pub action: ReconcileAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconcileOutcome {
    Complete(Box<SaveResult>),
    /// No effect was attempted. Only this response permits the client
    /// to allocate an ID and submit the corresponding recovery command.
    RecoveryRequired,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConfigToggle;

    #[test]
    fn save_and_barrier_round_trip_without_operation_identity() {
        let request = SaveRequest {
            epoch: u64::MAX,
            base: BaseRef { revision: 7 },
            edit: ConfigEdit::Toggle {
                field: ConfigToggle::AutoHideName,
                enabled: true,
            },
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            serde_json::from_slice::<SaveRequest>(&bytes).unwrap(),
            request
        );
        use crate::{ApplyError, PortsPolicyId};
        let ports = Some(PortsRuntime {
            ipv4: ApplyState::Applied(PortsPolicyId {
                rules: [7; 32],
                netd: Some((1, 2)),
            }),
            ipv6: ApplyState::Failed(ApplyError::FirewallRejected),
            last_attempt: Some(crate::PortsAttempt {
                source: crate::PortsSource::Edit,
                target_count: 2,
                netd_ready: None,
                detail: "firewall refused".into(),
                at_ms: 3,
            }),
        });
        for reply in [
            Ok(SaveResult {
                revision: 8,
                settings_changed: true,
                native: None,
                ports,
            }),
            Err(SaveError::StorageUnavailable),
            Err(SaveError::PersistenceUncertain),
            Err(SaveError::Refused(SubmitError::Busy)),
        ] {
            assert_eq!(
                serde_json::from_slice::<Result<SaveResult, SaveError>>(
                    &serde_json::to_vec(&reply).unwrap()
                )
                .unwrap(),
                reply
            );
        }
        for reply in [Ok(()), Err(SubmitError::Busy)] {
            assert_eq!(
                serde_json::from_slice::<Result<(), SubmitError>>(
                    &serde_json::to_vec(&reply).unwrap()
                )
                .unwrap(),
                reply
            );
        }
    }
}
