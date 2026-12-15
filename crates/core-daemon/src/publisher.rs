//! The core's published state, and the `state_since` long-poll over it.
//!
//! tarpc-free and host-tested: the epoch/revision adoption rule is exactly
//! the kind of thing that must not be checked only on a phone. A restart is a new `epoch`
//! whose `revision` starts over, so a client following a dead epoch is answered at once
//! rather than stalled on sequence numbers that are no longer comparable.

use tokio::sync::watch;
use vpnhide_core_rpc::{Published, STATE_HOLD, StateSnapshot};

/// Owns the current [`Published`] and wakes long polls when it changes.
pub struct Publisher {
    epoch: u64,
    tx: watch::Sender<Published>,
}

impl Publisher {
    /// Start an epoch at revision 1 with an initial snapshot.
    pub fn new(epoch: u64, mut initial: StateSnapshot) -> Self {
        crate::native_status::refresh(&mut initial);
        crate::autonomous::coordinator::invalidate_published(&mut initial, epoch);
        let (tx, _rx) = watch::channel(Published {
            epoch,
            revision: 1,
            snapshot: initial,
        });
        Publisher { epoch, tx }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<Published> {
        self.tx.subscribe()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn current(&self) -> Published {
        self.tx.borrow().clone()
    }

    /// Borrow the active facts without copying the app list. Keep the read
    /// short and perform no I/O while the publication is borrowed.
    pub(crate) fn inspect<T>(&self, read: impl FnOnce(&StateSnapshot) -> T) -> T {
        read(&self.tx.borrow().snapshot)
    }

    /// Publish a new snapshot, bumping the revision. Republishing an identical snapshot
    /// still bumps — callers that want to avoid a spurious wake should compare first.
    pub fn publish(&self, mut snapshot: StateSnapshot) {
        crate::native_status::refresh(&mut snapshot);
        crate::autonomous::coordinator::invalidate_published(&mut snapshot, self.epoch);
        self.tx.send_modify(|p| {
            p.revision += 1;
            p.snapshot = snapshot;
        });
    }

    /// Mutate the published snapshot in place, bumping the revision. Only touch the fields you
    /// own: this preserves everything else, so a config edit and an observation update never
    /// clobber each other's fields even if they interleave.
    pub fn update(&self, edit: impl FnOnce(&mut StateSnapshot)) {
        self.tx.send_modify(|p| {
            p.revision += 1;
            edit(&mut p.snapshot);
            crate::native_status::refresh(&mut p.snapshot);
            crate::autonomous::coordinator::invalidate_published(&mut p.snapshot, self.epoch);
        });
    }

    /// Publish only when the owning source changed its fields. The closure must
    /// leave state unchanged when returning false (including stale-source rejection).
    pub fn update_if_changed(&self, edit: impl FnOnce(&mut StateSnapshot) -> bool) {
        self.tx.send_if_modified(|published| {
            if edit(&mut published.snapshot) {
                crate::native_status::refresh(&mut published.snapshot);
                crate::autonomous::coordinator::invalidate_published(
                    &mut published.snapshot,
                    self.epoch,
                );
                published.revision += 1;
                true
            } else {
                false
            }
        });
    }

    /// The first published state newer than `(epoch, revision)` — the [`VpnhideCore`]
    /// long-poll body. Returns immediately when the caller's epoch is not this run, or
    /// when a strictly newer revision already exists; otherwise holds until one arrives
    /// or [`STATE_HOLD`] elapses, then returns the current state unchanged.
    ///
    /// [`VpnhideCore`]: vpnhide_core_rpc::VpnhideCore
    pub async fn state_since(&self, epoch: u64, revision: u64) -> Published {
        let mut rx = self.tx.subscribe();
        let current = rx.borrow_and_update().clone();
        if current.epoch != epoch || current.revision > revision {
            return current;
        }
        let deadline = tokio::time::sleep(STATE_HOLD);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => return self.tx.borrow().clone(),
                changed = rx.changed() => {
                    // Sender dropped (shutting down): answer with the last state we hold.
                    if changed.is_err() {
                        return self.tx.borrow().clone();
                    }
                    let next = rx.borrow_and_update().clone();
                    if next.epoch != epoch || next.revision > revision {
                        return next;
                    }
                }
            }
        }
    }
}

/// Measure the complete response, including the largest request ID. Config has
/// its own admission budget; variable diagnostic metadata must not kill the UDS.
pub(crate) fn response_size(value: &Published) -> usize {
    let response = tarpc::Response {
        request_id: u64::MAX,
        message: Ok(vpnhide_core_rpc::VpnhideCoreResponse::StateSince(
            value.clone(),
        )),
    };
    serde_json::to_vec(&response)
        .expect("publication serializes")
        .len()
}

pub(crate) fn bounded_response(mut value: Published) -> Published {
    let limit = vpnhide_core_rpc::MAX_FRAME_BYTES;
    if response_size(&value) <= limit {
        return value;
    }
    // Receipts remain queryable by ID; omit history before withdrawing current
    // observations. Never truncate the canonical policy or claim it is empty.
    value.snapshot.operations.clear();
    if response_size(&value) <= limit {
        return value;
    }
    let config = value.snapshot.config.take();
    let config_revision = value.snapshot.config_revision;
    value.snapshot = StateSnapshot {
        config,
        config_revision,
        mutation_held: true,
        startup_error: Some(
            "publication metadata exceeds RPC limit; observations unavailable".into(),
        ),
        ..StateSnapshot::default()
    };
    if response_size(&value) > limit {
        // A journal from an older build can contain an oversized candidate.
        value.snapshot.config = None;
        value.snapshot.startup_error = Some("stored config exceeds RPC limit".into());
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_selection_observation_and_retained_conflict_fit_the_real_rpc_envelope() {
        use vpnhide_core_rpc::{
            NativeBootOutcome, NativeBootStatus, NativeModuleEvidence, NativeRuntime, ZygiskTargets,
        };
        let mut evidence = crate::journal::selection_evidence_tests::fixture();
        evidence.modules = vec![
            NativeModuleEvidence {
                source: "\\".repeat(640),
                sha256: "a".repeat(64),
                name: "n".repeat(63),
                vermagic: "\\".repeat(1024),
                srcversion: Some("A".repeat(64)),
                build_id: "a".repeat(128)
            };
            vpnhide_core_rpc::MAX_NATIVE_MODULE_EVIDENCE
        ];
        assert!(evidence.valid());
        let value = Published {
            epoch: 1,
            revision: 1,
            snapshot: StateSnapshot {
                config: Some(vpnhide_core_rpc::CanonicalConfig::default()),
                runtime: vpnhide_core_rpc::Runtime {
                    native: NativeRuntime {
                        boot: Some(NativeBootStatus {
                            selection_evidence: Some(evidence.clone()),
                            selection_conflict: Some(evidence.clone()),
                            boot_id: "test".into(),
                            decided_epoch: 1,
                            decided_at_ms: 1,
                            updated_at_ms: 1,
                            outcome: NativeBootOutcome::NoBackend,
                            installed: vec![],
                            live: vec![],
                            staged: vec![],
                            kmod: None,
                            zygisk_targets: ZygiskTargets::NotInstalled,
                            obsolete_modules: vec![],
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let bounded = bounded_response(value);
        assert!(response_size(&bounded) <= vpnhide_core_rpc::MAX_FRAME_BYTES);
        assert!(bounded.snapshot.startup_error.is_none());
        let boot = bounded.snapshot.runtime.native.boot.unwrap();
        assert_eq!(boot.selection_evidence, Some(evidence.clone()));
        assert_eq!(boot.selection_conflict, Some(evidence));
    }

    #[test]
    fn oversized_observation_returns_bounded_explicit_failure_with_config_intact() {
        let config = vpnhide_core_rpc::CanonicalConfig::default();
        let value = Published {
            epoch: u64::MAX,
            revision: u64::MAX,
            snapshot: StateSnapshot {
                config: Some(config.clone()),
                startup_error: Some("x".repeat(2 * vpnhide_core_rpc::MAX_FRAME_BYTES)),
                ..Default::default()
            },
        };
        let bounded = bounded_response(value);
        assert!(response_size(&bounded) <= vpnhide_core_rpc::MAX_FRAME_BYTES);
        assert_eq!(bounded.snapshot.config, Some(config));
        assert!(bounded.snapshot.mutation_held);
        assert!(bounded.snapshot.startup_error.is_some());
    }

    fn snap(available: bool) -> StateSnapshot {
        StateSnapshot {
            config: available.then(vpnhide_core_rpc::CanonicalConfig::default),
            ..StateSnapshot::default()
        }
    }

    #[tokio::test]
    async fn newer_revision_returns_immediately() {
        let pub_ = Publisher::new(7, snap(false));
        pub_.publish(snap(true)); // revision 2
        let got = pub_.state_since(7, 1).await;
        assert_eq!(got.revision, 2);
        assert!(got.snapshot.config.is_some());
    }

    #[tokio::test]
    async fn a_dead_epoch_is_adopted_at_once_whatever_the_revision() {
        let pub_ = Publisher::new(9, snap(true));
        // Caller followed epoch 8 at a high revision; this run is 9 at revision 1.
        let got = pub_.state_since(8, u64::MAX).await;
        assert_eq!((got.epoch, got.revision), (9, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn holds_then_wakes_on_a_newer_publish() {
        let pub_ = std::sync::Arc::new(Publisher::new(1, snap(false)));
        let caller = pub_.clone();
        let poll = tokio::spawn(async move { caller.state_since(1, 1).await });
        // Nothing newer yet: the call is parked. Advance past a beat and publish.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        pub_.publish(snap(true));
        let got = poll.await.unwrap();
        assert_eq!(got.revision, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn returns_current_unchanged_after_the_hold() {
        let pub_ = std::sync::Arc::new(Publisher::new(1, snap(false)));
        let caller = pub_.clone();
        let poll = tokio::spawn(async move { caller.state_since(1, 1).await });
        tokio::time::advance(STATE_HOLD + std::time::Duration::from_secs(1)).await;
        let got = poll.await.unwrap();
        assert_eq!(got.revision, 1); // unchanged; the caller asks again
    }
}
