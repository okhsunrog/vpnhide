//! Live native-backend observation. Autonomous diagnostics owns its fixtures;
//! no foreign VPN presence or app split-tunnel membership is observed here.
use crate::runtime::{PACKAGES_LIST, package_files, watch_automatic_apps};
use crate::{CoreState, backend::BackendObservation};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use vpnhide_core_rpc::{SaveError, SubmitError};

pub(crate) const OBSERVATION_INTERVAL: Duration = Duration::from_secs(30);

/// A superseded observation has not established anything about the new
/// owner. Wait for the writer to finish instead of sleeping a full interval.
enum Refresh {
    Sampled(Option<vpnhide_core_rpc::NativeBackend>),
    Superseded,
}

impl Refresh {
    fn ready(&self, current: &vpnhide_core_rpc::StateSnapshot) -> bool {
        !current.runtime.applying()
            && current.operations_in_flight.is_empty()
            && match self {
                Self::Superseded => true,
                Self::Sampled(owner) => *owner != current.runtime.native.selected(),
            }
    }
}

async fn refresh_backend(state: &Arc<CoreState>) -> Refresh {
    use crate::{activation, backend};
    // Only this source owns live/installed evidence. Boot decision and delivery
    // receipts remain with their owner. A busy KPM read leaves the kernel
    // observation intact and cannot clear a previously confirmed conflict.
    refresh_zygisk_lifecycle(state).await;
    let (revision, before) = state
        .publisher
        .inspect(|s| (s.config_revision, s.runtime.native.clone()));
    let mut refresh = Refresh::Sampled(before.selected());
    let ctl = activation::kmod_ctl_path_from_env()
        .unwrap_or_else(|| Path::new("/proc/vpnhide_ctl").to_path_buf());
    let modules = backend::kernel_modules_from_env();
    let kpm = backend::kpm_lock_from_env();
    let owner = state.clone();
    let observed = tokio::task::spawn_blocking(move || {
        owner.while_installed(|| {
            backend::detect_managed(
                &ctl,
                modules
                    .as_deref()
                    .unwrap_or_else(|| Path::new(backend::MODULES_ROOT)),
                kpm.as_deref(),
            )
        })
    })
    .await;
    let Ok(Some(observed)) = observed else {
        return refresh;
    };
    state.publisher.update_if_changed(|snapshot| {
        // A delivery/boot transition after the read started supersedes this sample.
        let current = &snapshot.runtime.native;
        if snapshot.config_revision != revision
            || current.boot != before.boot
            || current.binding != before.binding
            || current.policy() == vpnhide_core_rpc::ApplyState::Applying
        {
            refresh = Refresh::Superseded;
            return false;
        }
        merge_backend_observation(&mut snapshot.runtime.native, observed)
    });
    refresh
}

async fn refresh_zygisk_lifecycle(state: &Arc<CoreState>) {
    let state = state.clone();
    let _ = tokio::task::spawn_blocking(move || state.refresh_zygisk_lifecycle()).await;
}

fn merge_backend_observation(
    current: &mut vpnhide_core_rpc::NativeRuntime,
    observation: BackendObservation,
) -> bool {
    let mut observed = observation.status;
    if current.observation.conflict() && !observation.conflict_excluded && !observed.conflict() {
        crate::backend::mark_runtime_conflict(&mut observed);
    }
    current.observe(observed)
}

// Wake the existing observer on a write or atomic replacement. Arm before
// sampling so a change during the read isn't lost. The fd watches only the
// package files, never all activity under /data/system. Readiness is only a hint:
// RuntimeWatch still checks the file and Core still resolves every profile.
fn package_signal(path: &Path) -> Option<AsyncFd<OwnedFd>> {
    let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
    let mask = WatchFlags::CLOSE_WRITE
        | WatchFlags::DELETE_SELF
        | WatchFlags::MOVE_SELF
        | WatchFlags::ONESHOT;
    let mut watching = false;
    for file in package_files(path) {
        watching |= inotify::add_watch(&fd, file, mask).is_ok();
    }
    if !watching {
        return None;
    }
    // SAFETY: AsyncFd takes the unique OwnedFd. Its descriptor is stable
    // until the registration is dropped and is never closed elsewhere.
    unsafe { AsyncFd::register_with_interest(fd, tokio::io::Interest::READABLE) }.ok()
}

async fn wait_for_package_change(signal: Option<AsyncFd<OwnedFd>>) {
    if let Some(fd) = signal
        && fd.readable().await.is_ok()
    {
        return;
    }
    // Missing file or no inotify access. The ordinary timeout still runs.
    std::future::pending().await
}

/// Refresh current backend evidence independently of foreign network state.
pub async fn supervise(state: Arc<CoreState>) {
    let mut watch = crate::runtime::RuntimeWatch::default();
    let mut publications = state.publisher.subscribe();
    while !state.retired() {
        let automatic = state.publisher.inspect(watch_automatic_apps);
        let signal = automatic
            .then(|| package_signal(Path::new(PACKAGES_LIST)))
            .flatten();
        let refresh = refresh_backend(&state).await;
        let revision = publications.borrow().revision;
        let worker = state.clone();
        let (next, busy) = tokio::task::spawn_blocking(move || {
            let Some(before) = worker.watch_input() else {
                return (watch, true);
            };
            let mut next = watch.clone();
            let changes = next.sample(&before);
            match worker.reconcile_observation(before, changes) {
                Ok(()) => (next, false),
                Err(SaveError::Refused(SubmitError::Busy)) => (watch, true),
                Err(_) => (watch, false),
            }
        })
        .await
        .unwrap_or_default();
        watch = next;
        // Ports can finish while the initial app list is in flight. Its
        // publication invalidates the sample without changing the backend.
        // Wait for a newer settled state, never spin on a hold or PM error.
        tokio::select! {
            _ = tokio::time::sleep(OBSERVATION_INTERVAL) => {}
            _ = wait_for_package_change(signal) => {}
            _ = publications.wait_for(|p| {
                refresh.ready(&p.snapshot)
                    || automatic != watch_automatic_apps(&p.snapshot)
                    || (automatic && busy && p.revision != revision
                        && Refresh::Superseded.ready(&p.snapshot)
                        && vpnhide_core_rpc::recovery::allows_save(&p.snapshot))
            }) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn package_signal_handles_atomic_replacement_and_rearms_for_in_place_updates() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("packages.list");
        assert!(package_signal(&path).is_none());
        std::fs::write(&path, "old").unwrap();
        let signal = package_signal(&path);
        let other = root.path().join("other");
        std::fs::write(&other, "new").unwrap();
        assert!(
            tokio::time::timeout(
                Duration::from_millis(50),
                signal.as_ref().unwrap().readable(),
            )
            .await
            .is_err()
        );
        std::fs::rename(&other, &path).unwrap();
        tokio::time::timeout(Duration::from_secs(2), wait_for_package_change(signal))
            .await
            .unwrap();
        let signal = package_signal(&path);
        std::fs::write(&path, "updated").unwrap();
        tokio::time::timeout(Duration::from_secs(2), wait_for_package_change(signal))
            .await
            .unwrap();
        let profile = root.path().join("users/10/package-restrictions.xml");
        std::fs::create_dir_all(profile.parent().unwrap()).unwrap();
        std::fs::write(&profile, "before").unwrap();
        let signal = package_signal(&path);
        std::fs::write(&other, "profile copy").unwrap();
        std::fs::rename(&other, &profile).unwrap();
        tokio::time::timeout(Duration::from_secs(2), wait_for_package_change(signal))
            .await
            .unwrap();
    }
    #[test]
    fn runtime_observation_preserves_boot_and_delivery_evidence() {
        use vpnhide_core_rpc::{
            NativeBackend, NativeBootOutcome, NativeBootStatus, NativeObservation,
            ObservationFreshness, SelectionMode, ZygiskTargets,
        };
        let boot = NativeBootStatus {
            selection_evidence: None,
            selection_conflict: None,
            boot_id: "boot-before-observation".into(),
            decided_epoch: 7,
            decided_at_ms: 1,
            updated_at_ms: 2,
            outcome: NativeBootOutcome::Selected {
                backend: NativeBackend::Kpm,
                mode: SelectionMode::Loaded,
                filesystem_hiding: Some(true),
            },
            installed: vec![NativeBackend::Kpm],
            live: vec![NativeBackend::Kpm],
            staged: vec![],
            kmod: None,
            zygisk_targets: ZygiskTargets::Retired,
            obsolete_modules: vec![],
        };
        let mut native = vpnhide_core_rpc::NativeRuntime {
            boot: Some(boot.clone()),
            observation: NativeObservation {
                owner: vpnhide_core_rpc::ObservedOwner::KpmWithoutTelemetry,
                ..Default::default()
            },
            ..crate::native_status::selected_fixture(NativeBackend::Kpm)
        };
        let observed = || BackendObservation {
            status: NativeObservation {
                installed: vec![NativeBackend::Kpm],
                owner: vpnhide_core_rpc::ObservedOwner::KpmUnavailable,
                ..Default::default()
            },
            conflict_excluded: false,
        };
        assert!(merge_backend_observation(&mut native, observed()));
        assert_eq!(native.observation.current(), None);
        assert_eq!(
            native.observation.freshness(),
            ObservationFreshness::Unknown
        );
        assert!(!merge_backend_observation(&mut native, observed()));
        assert_eq!(native.boot, Some(boot));
        assert_eq!(native.selected(), Some(NativeBackend::Kpm));
        assert_eq!(native.applied(), Some(NativeBackend::Kpm));
    }

    #[test]
    fn a_confirmed_conflict_requires_positive_evidence_to_clear() {
        use vpnhide_core_rpc::{NativeBackend, NativeObservation};
        let mut current = vpnhide_core_rpc::NativeRuntime::default();
        crate::backend::mark_runtime_conflict(&mut current.observation);
        let observed = |error, conflict_excluded| BackendObservation {
            status: NativeObservation {
                owner: vpnhide_core_rpc::ObservedOwner::Live(
                    vpnhide_core_rpc::NativeRuntimeStatus {
                        backend: NativeBackend::Builtin,
                        kernel_version: 1,
                        installed_hooks: 3,
                        status_error: 0,
                    },
                ),
                kpm_observation_error: error,
                ..Default::default()
            },
            conflict_excluded,
        };
        assert!(merge_backend_observation(
            &mut current,
            observed(Some("KPM unreadable".into()), false)
        ));
        assert!(current.observation.conflict());
        assert_eq!(current.observation.current(), None);
        assert!(merge_backend_observation(
            &mut current,
            observed(None, true)
        ));
        assert!(!current.observation.conflict());
        assert_eq!(current.observation.current(), Some(NativeBackend::Builtin));
    }
}
