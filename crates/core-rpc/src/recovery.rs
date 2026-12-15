//! One recovery policy shared by core admission and the typed app projection.
use crate::{ConfigPhase, StateSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    Repair,
    SetSuperkey,
    ClearSuperkey,
    Cleanup,
    FullReset,
}

/// Scope of an unfinished manager operation, independent of Save history.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaintenanceGuard {
    #[default]
    Clear,
    /// An installed or staged component still owns data that reset would remove.
    Preserve,
    /// The manager may have installed or withdrawn a Native component.
    NativeUncertain,
    /// The Core replacement itself is unresolved.
    Exclusive,
}

impl MaintenanceGuard {
    pub fn blocks_runtime(self) -> bool {
        matches!(self, Self::NativeUncertain | Self::Exclusive)
    }

    pub fn blocks(self, action: RecoveryAction) -> bool {
        match self {
            Self::Clear => false,
            Self::Preserve => matches!(action, RecoveryAction::FullReset | RecoveryAction::Cleanup),
            Self::NativeUncertain | Self::Exclusive => true,
        }
    }
}

/// Only the affected receiver is held. A pending canonical write, secret
/// or destructive cleanup still has to settle before unrelated edits.
pub fn allows_save(state: &StateSnapshot) -> bool {
    state.storage_fault.is_none()
        && state.startup_error.is_none()
        && state.maintenance_guard != MaintenanceGuard::Exclusive
        && (!state.mutation_held || !state.held_resources.is_empty())
        && state.held_resources.iter().all(|p| match p {
            ConfigPhase::Maintenance => {
                state.maintenance_guard == MaintenanceGuard::NativeUncertain
            }
            ConfigPhase::Persist | ConfigPhase::Cleanup | ConfigPhase::Secret => false,
            ConfigPhase::Native | ConfigPhase::Ports => true,
        })
}

/// Persist uncertainty must be read back before changing a credential setting.
/// These are new explicit recovery commands, never replay of an old operation.
pub fn permits_held(action: RecoveryAction, held: &[ConfigPhase]) -> bool {
    !matches!(
        action,
        RecoveryAction::SetSuperkey | RecoveryAction::ClearSuperkey
    ) || !held.contains(&ConfigPhase::Persist)
}

/// Automatic boot repair may restore only independent runtime resources. Unlike
/// explicit user repair, it must not resolve/retry a held effect. Native delivery
/// also depends on credentials; every delivery depends on known canonical intent.
pub fn permits_boot_phase(phase: ConfigPhase, held: &[ConfigPhase]) -> bool {
    if held.contains(&ConfigPhase::Maintenance)
        || held.contains(&ConfigPhase::Persist)
        || held.contains(&phase)
    {
        return false;
    }
    match phase {
        ConfigPhase::Native => !held.contains(&ConfigPhase::Secret),
        ConfigPhase::Ports => true,
        // Persist is a no-op in a repair without runtime writers.
        ConfigPhase::Persist => true,
        ConfigPhase::Secret | ConfigPhase::Cleanup | ConfigPhase::Maintenance => false,
    }
}

pub fn refusal(state: &StateSnapshot, action: RecoveryAction) -> Option<&'static str> {
    if state.storage_fault.is_some() {
        return Some("storage_fault_restart_required");
    }
    if state.startup_error.is_some() {
        return Some("startup_fault");
    }
    if !state.operations_in_flight.is_empty() {
        return Some("operation_in_flight");
    }
    if state.maintenance_guard.blocks(action) {
        return Some("maintenance_active");
    }
    if !permits_held(action, &state.held_resources) {
        return Some("persist_uncertain");
    }
    if state.config.is_none()
        && (matches!(
            action,
            RecoveryAction::SetSuperkey | RecoveryAction::ClearSuperkey
        ) || (action == RecoveryAction::Repair
            && !state.held_resources.contains(&ConfigPhase::Persist)
            && !state
                .runtime
                .native
                .zygisk_revocation
                .as_ref()
                .is_some_and(|r| r.pending())))
    {
        return Some("config_missing");
    }
    if action == RecoveryAction::FullReset && (state.debug_lease || !state.debug_leases.is_empty())
    {
        return Some("capture_active");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_hold_combination_keeps_independent_recovery_available() {
        let phases = [
            ConfigPhase::Persist,
            ConfigPhase::Secret,
            ConfigPhase::Cleanup,
            ConfigPhase::Native,
            ConfigPhase::Ports,
        ];
        for bits in 0..32 {
            let state = StateSnapshot {
                config: Some(Default::default()),
                mutation_held: bits != 0,
                held_resources: phases
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| bits & (1 << i) != 0)
                    .map(|(_, p)| *p)
                    .collect(),
                ..Default::default()
            };
            for action in [
                RecoveryAction::Repair,
                RecoveryAction::Cleanup,
                RecoveryAction::FullReset,
            ] {
                assert_eq!(refusal(&state, action), None);
            }
            for action in [RecoveryAction::SetSuperkey, RecoveryAction::ClearSuperkey] {
                assert_eq!(refusal(&state, action).is_none(), bits & 1 == 0);
            }
        }
    }
    #[test]
    fn missing_config_repair_exception_requires_exact_pending_revocation_and_normal_fault_gates() {
        use crate::{ZygiskAuthorizationRef, ZygiskRevocationState as S, ZygiskRevocationStatus};
        let mut snapshot = StateSnapshot {
            held_resources: vec![ConfigPhase::Native],
            ..Default::default()
        };
        assert_eq!(
            refusal(&snapshot, RecoveryAction::Repair),
            Some("config_missing")
        );
        for state in [S::Running, S::Unknown, S::Confirmed] {
            snapshot.runtime.native.zygisk_revocation = Some(ZygiskRevocationStatus {
                operation: Some(43),
                current_boot: "boot".into(),
                authorization: ZygiskAuthorizationRef {
                    operation: 42,
                    boot_id: "boot".into(),
                    generation: 42,
                    policy_sha256: "a".repeat(64),
                    directory_device: 1,
                    directory_inode: 2,
                },
                state,
            });
            assert_eq!(
                refusal(&snapshot, RecoveryAction::Repair),
                if state == S::Confirmed {
                    Some("config_missing")
                } else {
                    None
                }
            );
            snapshot.operations_in_flight.push(crate::OperationId(44));
            assert_eq!(
                refusal(&snapshot, RecoveryAction::Repair),
                Some("operation_in_flight")
            );
            snapshot.operations_in_flight.clear();
            snapshot.storage_fault = Some("fault".into());
            assert_eq!(
                refusal(&snapshot, RecoveryAction::Repair),
                Some("storage_fault_restart_required")
            );
            snapshot.storage_fault = None;
            snapshot.startup_error = Some("fault".into());
            assert_eq!(
                refusal(&snapshot, RecoveryAction::Repair),
                Some("startup_fault")
            );
            snapshot.startup_error = None;
        }
    }
}
