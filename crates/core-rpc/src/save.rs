//! Ordinary field edits return the current result directly. No receipt lookup.
use crate::{BaseRef, ConfigEdit, FamilyApplyOutcome, PhaseOutcome, SubmitError};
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
    pub native: ApplyResult,
    pub ports: PortsResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplyResult {
    Unchanged,
    Applied,
    Unavailable,
    Failed,
    Unknown,
}

impl ApplyResult {
    pub fn phase(self) -> Option<PhaseOutcome> {
        Some(match self {
            Self::Unchanged => return None,
            Self::Applied => PhaseOutcome::Confirmed,
            Self::Unavailable => PhaseOutcome::NotAttempted,
            Self::Failed => PhaseOutcome::FailedKnown,
            Self::Unknown => PhaseOutcome::Unknown,
        })
    }
}

impl From<FamilyApplyOutcome> for ApplyResult {
    fn from(value: FamilyApplyOutcome) -> Self {
        match value {
            FamilyApplyOutcome::Confirmed => Self::Applied,
            FamilyApplyOutcome::FailedKnown => Self::Failed,
            FamilyApplyOutcome::Unknown => Self::Unknown,
            FamilyApplyOutcome::NotAttempted => Self::Unavailable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortsResult {
    pub ipv4: ApplyResult,
    pub ipv6: ApplyResult,
}

impl PortsResult {
    pub fn both(result: ApplyResult) -> Self {
        Self {
            ipv4: result,
            ipv6: result,
        }
    }

    pub fn overall(self) -> ApplyResult {
        use ApplyResult::*;
        match (self.ipv4, self.ipv6) {
            (Unknown, _) | (_, Unknown) => Unknown,
            (Failed, _) | (_, Failed) => Failed,
            (Unavailable, _) | (_, Unavailable) => Unavailable,
            (Applied, _) | (_, Applied) => Applied,
            (Unchanged, Unchanged) => Unchanged,
        }
    }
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
        let ports = PortsResult {
            ipv4: ApplyResult::Applied,
            ipv6: ApplyResult::Failed,
        };
        assert_eq!(ports.overall(), ApplyResult::Failed);
        for reply in [
            Ok(SaveResult {
                revision: 8,
                native: ApplyResult::Unchanged,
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
