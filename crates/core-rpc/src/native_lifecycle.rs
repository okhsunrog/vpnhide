//! Published Zygisk policy is an input for new processes. Self-tests measure behavior.
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZygiskAuthorizationRef {
    pub operation: u64,
    pub boot_id: String,
    pub generation: u64,
    pub policy_sha256: String,
    pub directory_device: u64,
    pub directory_inode: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZygiskPublication {
    NotObserved,
    Matching,
    Absent,
    Different,
    Unknown,
    PriorBoot,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZygiskLifecycle {
    pub expected: ZygiskAuthorizationRef,
    pub core_epoch: u64,
    /// Point-in-time observation, not a continuous liveness guarantee.
    pub observed_at_boot_ms: Option<u64>,
    pub publication: ZygiskPublication,
}
impl ZygiskLifecycle {
    pub fn pending(expected: ZygiskAuthorizationRef, core_epoch: u64) -> Self {
        Self {
            expected,
            core_epoch,
            observed_at_boot_ms: None,
            publication: ZygiskPublication::NotObserved,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_policy_publication_roundtrips_without_a_process_inventory() {
        for publication in [
            ZygiskPublication::NotObserved,
            ZygiskPublication::Matching,
            ZygiskPublication::Absent,
            ZygiskPublication::Different,
            ZygiskPublication::Unknown,
            ZygiskPublication::PriorBoot,
        ] {
            let mut state = crate::StateSnapshot::default();
            state.runtime.native.zygisk_lifecycle = Some(ZygiskLifecycle::pending(
                ZygiskAuthorizationRef {
                    operation: 5,
                    boot_id: "boot".into(),
                    generation: 5,
                    policy_sha256: "a".repeat(64),
                    directory_device: 1,
                    directory_inode: 2,
                },
                7,
            ));
            let lifecycle = state.runtime.native.zygisk_lifecycle.as_mut().unwrap();
            lifecycle.publication = publication;
            let decoded: crate::StateSnapshot =
                serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
            assert_eq!(decoded, state);
            assert!(decoded.autonomous_assessment.is_none());
        }
    }
}

/// Logical authorization revocation does not unload code from existing processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZygiskRevocationState {
    Running,
    Confirmed,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZygiskRevocationStatus {
    pub operation: Option<u64>,
    pub current_boot: String,
    pub authorization: ZygiskAuthorizationRef,
    pub state: ZygiskRevocationState,
}
impl ZygiskRevocationStatus {
    pub fn pending(&self) -> bool {
        self.state != ZygiskRevocationState::Confirmed
    }
}
