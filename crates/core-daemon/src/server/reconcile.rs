//! Decide on the writer whether the request can finish directly. Only a
//! proven no-effect handoff lets a client enter specialized recovery.
use super::save::Reconcile;
use super::*;
use vpnhide_core_rpc::{
    NativeBackend, ReconcileAction, ReconcileOutcome, ReconcileRequest, SaveError,
    recovery::{RecoveryAction, refusal},
};

impl CoreState {
    pub(super) fn needs_activation_recovery(&self) -> bool {
        let startup = {
            let store = self.engine.store.lock().expect("config mutex");
            if store.journal.has_unknown() {
                return true;
            }
            store.journal.native_startup.is_some()
        };
        self.native_handle().is_some_and(|handle| {
            let boot = handle.lock().expect("native boot");
            match boot.selected() {
                Some(NativeBackend::Zygisk) => true,
                Some(NativeBackend::Builtin | NativeBackend::Kmod | NativeBackend::Kpm) => false,
                None => boot.pending_authentication() || startup || boot.env.has_bundled_payloads(),
            }
        })
    }

    pub(super) fn reconcile_requested(
        &self,
        request: ReconcileRequest,
        deadline: std::time::Instant,
        cancelled: CancellationToken,
    ) -> Result<ReconcileOutcome, SaveError> {
        let ReconcileRequest {
            epoch,
            base,
            action,
        } = request;
        if cancelled.is_cancelled() || std::time::Instant::now() >= deadline {
            return Err(SubmitError::Busy.into());
        }
        if epoch != self.publisher.epoch() || base.revision > self.config_revision() {
            return Err(SubmitError::Conflict {
                field: "worker epoch or revision".into(),
            }
            .into());
        }
        let source = match action {
            ReconcileAction::PrepareSelfTargets => Some(self.target_source(base)?),
            ReconcileAction::Repair => None,
        };
        self.call_writer(move |state| {
            if cancelled.is_cancelled() || std::time::Instant::now() >= deadline {
                return Err(SubmitError::Busy.into());
            }
            if let Some(source) = source {
                return state
                    .prepare_current_targets(base, source, false)
                    .map(|result| {
                        result.map_or(ReconcileOutcome::RecoveryRequired, |value| {
                            ReconcileOutcome::Complete(Box::new(value))
                        })
                    });
            }
            let snapshot = state.snapshot();
            if snapshot.storage_fault.is_some() || snapshot.startup_error.is_some() {
                return Err(SaveError::StorageUnavailable);
            }
            if refusal(&snapshot, RecoveryAction::Repair).is_some() {
                return Err(SubmitError::Busy.into());
            }
            if state.needs_activation_recovery() {
                return Ok(ReconcileOutcome::RecoveryRequired);
            }
            let config = snapshot.config.ok_or(SubmitError::Unavailable)?;
            state
                .reconcile(config, snapshot.config_revision, Reconcile::Repair)
                .map(|result| ReconcileOutcome::Complete(Box::new(result)))
        })?
    }
}
