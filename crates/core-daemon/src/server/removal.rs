//! Explicit removal is the last job of the single writer. Ordinary reset,
//! manager disable/uninstall and worker shutdown never enter this path.
use super::*;
use crate::maintenance::{removal::InstalledCore, replacement::PreparationPermit};
use std::{fs::File, time::Instant};
use vpnhide_core_rpc::{
    RemovalResult as Outcome,
    recovery::{RecoveryAction, refusal},
};

impl CoreState {
    fn removal_result(&self) -> Option<Outcome> {
        *self.removal.try_read().ok()?
    }

    pub(crate) fn retired(&self) -> bool {
        self.removal_result().is_some()
    }

    // Both the dashboard and the observer can create a KPM control lock.
    // A read started by the reset publication must not recreate erased data.
    pub(crate) fn while_installed<T>(&self, read: impl FnOnce() -> T) -> Option<T> {
        let status = self.removal.try_read().ok()?;
        status.is_none().then(read)
    }

    pub(super) fn remove_vpn_hide(
        &self,
        epoch: u64,
        base: BaseRef,
        deadline: Instant,
        token: CancellationToken,
    ) -> Outcome {
        if let Some(result) = self.removal_result() {
            return result;
        }
        self.call_writer(move |state| {
            if token.is_cancelled() || Instant::now() >= deadline {
                return Outcome::Busy;
            }
            let Ok(exe) = File::open("/proc/self/exe") else {
                return Outcome::UnverifiedInstall;
            };
            state.remove_on_writer(epoch, base, &exe, 0)
        })
        .unwrap_or_else(|_| self.removal_result().unwrap_or(Outcome::Busy))
    }

    fn remove_on_writer(&self, epoch: u64, base: BaseRef, running: &File, uid: u32) -> Outcome {
        if epoch != self.publisher.epoch() || base.revision != self.config_revision() {
            return Outcome::Changed;
        }
        let Some(_permit) = PreparationPermit::acquire(self.replacement_preparing.clone()) else {
            return Outcome::Busy;
        };
        if self
            .publisher
            .inspect(|s| refusal(s, RecoveryAction::FullReset).is_some())
            || self
                .engine
                .store
                .lock()
                .expect("config mutex")
                .journal
                .has_unknown()
            || self.logcat.is_active()
            || self.debug_lease_held()
        {
            return Outcome::Busy;
        }
        let Ok(paths) = self.projection_paths() else {
            return Outcome::UnverifiedInstall;
        };
        if self.config_path.as_ref() != Some(&paths.root.join("data/system/vpnhide_config.json"))
            || paths.persistent != paths.root.join("data/adb/vpnhide/core")
        {
            return Outcome::UnverifiedInstall;
        }
        let module = match InstalledCore::capture(&paths.root, running, uid) {
            Ok(module) => module,
            Err(reason) => return reason,
        };
        // Resolve the actual grant before reset can erase anything. A historical
        // receipt alone cannot authorize revocation in a new installation.
        {
            let store = self.engine.store.lock().expect("config mutex");
            if crate::native_boot::transition::revocable_authority(&store.journal, &paths.source())
                .is_err()
            {
                return Outcome::UnverifiedInstall;
            }
        }
        let result = self
            .diagnostics
            .while_idle(|| {
                let Ok(mut status) = self.removal.try_write() else {
                    return Outcome::Busy;
                };
                if !self.clear_for_removal(base) {
                    return Outcome::CleanupFailed;
                }
                if module.schedule(&paths.root, running).is_err() {
                    return Outcome::NotScheduled;
                }
                // Once marked, even a failed final erase must not admit more
                // mutations. A new worker is possible only after manager recovery.
                let outcome = if crate::effects::erase_private_state(&paths.root).is_ok() {
                    Outcome::PendingReboot
                } else {
                    Outcome::Incomplete
                };
                *status = Some(outcome);
                outcome
            })
            .unwrap_or(Outcome::Busy);
        if self.retired() {
            self.diagnostics.cancel();
        }
        result
    }

    fn clear_for_removal(&self, base: BaseRef) -> bool {
        let Ok(op) = self.issue_operation_id_direct() else {
            return false;
        };
        if self
            .execute_durable(op, base, DurableAction::FullReset, None, None)
            .is_err()
            || self.storage_unavailable()
        {
            return false;
        }
        let store = self.engine.store.lock().expect("config mutex");
        // A missing runtime can fail to unload a live policy. Reboot ends it.
        // Never discard an uncertain effect, failed deletion or pending grant.
        store.config.is_none()
            && !store.journal.has_unknown()
            && store.journal.get(op).is_some_and(|entry| {
                entry.record.phases.iter().any(|p| {
                    p.phase == ConfigPhase::Cleanup && p.outcome == PhaseOutcome::Confirmed
                })
            })
    }
}

#[cfg(test)]
mod tests;
