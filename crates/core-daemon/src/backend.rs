//! Central native-backend observation. Core owns boot selection and delivery;
//! these read-only runtime observations qualify liveness without replacing those facts.
//!
//! `active` comes from **runtime identity**, not a module directory merely existing: the
//! kernel control node reports the live backend id. `installed` is the weaker "module present
//! on disk" signal. This slice covers the kernel families (Kmod/Builtin, one shared control
//! node) and KPM (authenticated runtime enumeration plus telemetry identity).
//! KPM management is explicitly enabled with its lock path. Zygisk file delivery
//! is separately enabled; selection/publication never invent runtime liveness.
//!
//! `detect` is read-only and safe against the live node from the dev sandbox. The
//! once-per-boot selection and loading live in [`crate::native_boot`].

use std::path::Path;

use vpnhide_activator::{BUILTIN_BACKEND_ID, CoreKpm, KMOD_BACKEND_ID, KpmRuntimeObservation};
use vpnhide_core_rpc::{NativeBackend, NativeObservation, NativeRuntimeStatus, ObservedOwner};

/// The production module root; each backend installs a directory (or artifact) under it.
pub const MODULES_ROOT: &str = "/data/adb/modules";

/// Explicit opt-in to kmod loading while legacy boot ownership is being migrated.
/// Unset means core may manage an existing kernel node, but never calls insmod.
pub const KERNEL_MODULES_ENV: &str = "VPNHIDE_KERNEL_MODULES";
/// Opt-in to KPM management; production must use the same lock as legacy readers.
/// No default until the sole-writer cutover is implemented.
pub const KPM_LOCK_ENV: &str = "VPNHIDE_KPM_LOCK";

pub fn kpm_lock_from_env() -> Option<std::path::PathBuf> {
    std::env::var_os(KPM_LOCK_ENV)
        .filter(|p| !p.is_empty())
        .map(Into::into)
}

pub struct BackendObservation {
    pub status: NativeObservation,
    /// Fresh evidence that at least one of the two runtime sources is absent.
    pub(crate) conflict_excluded: bool,
}

/// Observe KPM independently when its management channel is enabled.
pub fn detect_managed(ctl: &Path, modules: &Path, kpm_lock: Option<&Path>) -> BackendObservation {
    let kernel = detect(ctl, modules);
    combine_runtime(kernel, kpm_lock.map(CoreKpm::observe_runtime))
}

fn combine_runtime(
    mut kernel: NativeObservation,
    kpm: Option<KpmRuntimeObservation>,
) -> BackendObservation {
    use KpmRuntimeObservation::{Absent, InventoryOnly, Present, Unknown};
    let kernel_absent = matches!(kernel.owner, ObservedOwner::Absent);
    let conflict_excluded = kernel_absent || matches!(&kpm, Some(Absent | InventoryOnly));
    match kpm {
        None | Some(Absent) => {}
        Some(InventoryOnly) => kernel.kpm_inventory_only = true,
        Some(Unknown(detail)) => {
            if kernel_absent {
                kernel.owner = ObservedOwner::KpmUnavailable;
            }
            kernel.kpm_observation_error = Some(detail);
        }
        Some(Present(status)) => {
            if kernel.current().is_some() {
                mark_runtime_conflict(&mut kernel);
            }
            match status {
                Ok(status) if kernel_absent => {
                    let status = runtime_status(NativeBackend::Kpm, status);
                    kernel.owner = ObservedOwner::Live(status);
                }
                Ok(_) => {}
                Err(detail) => {
                    if kernel_absent {
                        kernel.owner = ObservedOwner::KpmWithoutTelemetry;
                    }
                    kernel.kpm_observation_error = Some(detail);
                }
            }
        }
    }
    BackendObservation {
        status: kernel,
        conflict_excluded,
    }
}

pub(crate) fn mark_runtime_conflict(status: &mut NativeObservation) {
    status.owner = ObservedOwner::Conflict;
}

pub fn kernel_modules_from_env() -> Option<std::path::PathBuf> {
    std::env::var_os(KERNEL_MODULES_ENV)
        .filter(|p| !p.is_empty())
        .map(Into::into)
}

fn runtime_status(backend: NativeBackend, status: vpnhide_protocol::Status) -> NativeRuntimeStatus {
    NativeRuntimeStatus {
        backend,
        kernel_version: status.kver,
        installed_hooks: status.hooks,
        status_error: status.error,
    }
}

fn observe_kernel_status(ctl: &Path) -> Result<Option<NativeRuntimeStatus>, String> {
    let text = match std::fs::read(ctl) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let status = vpnhide_protocol::parse_status_fields(&text)
        .and_then(|fields| fields.complete())
        .ok_or("invalid or incomplete kernel status")?;
    let backend = kernel_backend_from_id(status.backend)
        .ok_or_else(|| format!("unknown kernel backend 0x{:x}", status.backend))?;
    Ok(Some(runtime_status(backend, status)))
}
fn observe_kernel(ctl: &Path) -> Result<Option<NativeBackend>, String> {
    observe_kernel_status(ctl).map(|status| status.map(|status| status.backend))
}
/// Projection can wait for PackageManager. Recheck root facts immediately before
/// publishing Zygisk so a newly live kernel/KPM owner prevents conflicting policy.
pub fn check_zygisk_dispatch(ctl: &Path) -> Result<(), String> {
    if observe_kernel(ctl)?.is_some() {
        return Err("kernel backend became active before Zygisk publication".into());
    }
    match vpnhide_activator::observed_kpm_loaded() {
        Ok(false) => {}
        Ok(true) => return Err("KPM became active before Zygisk publication".into()),
        Err(error) => return Err(format!("KPM ownership could not be rechecked: {error}")),
    }
    Ok(())
}

/// The module directory basename for each backend (its "installed" evidence).
fn module_dir(backend: NativeBackend) -> &'static str {
    match backend {
        NativeBackend::Kmod => "vpnhide_kmod",
        NativeBackend::Builtin => "vpnhide_builtin",
        NativeBackend::Kpm => "vpnhide_kpm",
        NativeBackend::Zygisk => "vpnhide_zygisk",
    }
}

/// Map a kernel control-node backend id to a family. `None` for a foreign/unknown owner —
/// which must never be treated as one of ours (§2/§9: refuse, do not misconfigure).
pub fn kernel_backend_from_id(id: u32) -> Option<NativeBackend> {
    if id == BUILTIN_BACKEND_ID {
        Some(NativeBackend::Builtin)
    } else if id == KMOD_BACKEND_ID {
        Some(NativeBackend::Kmod)
    } else {
        None
    }
}

/// Observe the native backend: the live kernel family from `ctl_path` (read-only) and every
/// backend whose module is present under `modules_root`.
pub fn detect(ctl_path: &Path, modules_root: &Path) -> NativeObservation {
    // One complete status read owns both identity and hook-installation telemetry.
    let observed = observe_kernel_status(ctl_path);
    // Installed: module directories present. In ConfigPhase/enum order for a stable list.
    let installed = [
        NativeBackend::Kmod,
        NativeBackend::Builtin,
        NativeBackend::Kpm,
        NativeBackend::Zygisk,
    ]
    .into_iter()
    .filter(|&b| modules_root.join(module_dir(b)).exists())
    .collect();

    NativeObservation {
        installed,
        owner: match observed {
            Ok(Some(status)) => ObservedOwner::Live(status),
            Ok(None) => ObservedOwner::Absent,
            Err(error) => ObservedOwner::KernelUnavailable(error),
        },
        kpm_observation_error: None,
        kpm_inventory_only: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use vpnhide_core_rpc::ObservationFreshness;

    fn write_status(dir: &Path, backend_hex: &str) -> std::path::PathBuf {
        let path = dir.join("vpnhide_ctl");
        fs::write(
            &path,
            format!(
                "vpnhide 1 status\nbackend 0x{backend_hex}\nkver 0x60100\nhooks 0x3ff\nerror 0x0\n"
            ),
        )
        .unwrap();
        path
    }

    #[test]
    fn inventory_only_is_positive_runtime_evidence_but_excludes_a_loaded_kpm() {
        let absent = NativeObservation {
            owner: ObservedOwner::Absent,
            ..Default::default()
        };
        let observed = combine_runtime(absent.clone(), Some(KpmRuntimeObservation::InventoryOnly));
        assert!(observed.conflict_excluded);
        assert!(observed.status.kpm_inventory_only);
        assert_eq!(observed.status.owner, ObservedOwner::Absent);
        assert_eq!(observed.status.kpm_observation_error, None);
        let old_json = serde_json::to_value(&absent).unwrap();
        assert!(old_json.get("kpm_inventory_only").is_none());
        assert_eq!(
            serde_json::from_value::<NativeObservation>(old_json).unwrap(),
            absent
        );
        let dir = tempfile::tempdir().unwrap();
        let builtin = detect(&write_status(dir.path(), "4"), dir.path());
        let observed = combine_runtime(builtin, Some(KpmRuntimeObservation::InventoryOnly));
        assert!(observed.conflict_excluded);
        assert_eq!(observed.status.current(), Some(NativeBackend::Builtin));
    }

    #[test]
    fn confirmed_competing_owners_are_not_an_unavailable_or_successful_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let kernel = detect(&write_status(dir.path(), "4"), dir.path());
        let kpm = vpnhide_protocol::Status {
            backend: 1,
            kver: 1,
            hooks: 0x3ff,
            error: 0,
        };
        for status in [Ok(kpm), Err("inventory found KPM without status".into())] {
            let observed =
                combine_runtime(kernel.clone(), Some(KpmRuntimeObservation::Present(status)));
            assert!(!observed.conflict_excluded);
            assert!(observed.status.conflict());
            assert_eq!(observed.status.current(), None);
            assert_eq!(observed.status.status(), None);
            let mut snapshot = vpnhide_core_rpc::StateSnapshot {
                runtime: vpnhide_core_rpc::Runtime {
                    native: vpnhide_core_rpc::NativeRuntime {
                        observation: observed.status,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            };
            snapshot.refresh_restart_scope();
            assert_eq!(
                snapshot.native_view().setup,
                vpnhide_core_rpc::NativeSetupHealth::RuntimeConflict
            );
        }
    }

    #[test]
    fn kpm_uncertainty_preserves_only_positive_kernel_observation() {
        let dir = tempfile::tempdir().unwrap();
        let ctl = write_status(dir.path(), "4");
        let kernel = detect(&ctl, dir.path());
        let unavailable = || Some(KpmRuntimeObservation::Unknown("unrecognized ABI".into()));
        let observed = combine_runtime(kernel.clone(), unavailable());
        assert!(!observed.conflict_excluded);
        assert_eq!(observed.status.freshness(), ObservationFreshness::Current);
        assert_eq!(observed.status.status(), kernel.status());
        assert_eq!(observed.status.current(), Some(NativeBackend::Builtin));
        assert_eq!(
            observed.status.kpm_observation_error.as_deref(),
            Some("unrecognized ABI")
        );
        assert!(!observed.status.conflict());

        fs::remove_file(&ctl).unwrap();
        let observed = combine_runtime(detect(&ctl, dir.path()), unavailable());
        assert_eq!(observed.status.freshness(), ObservationFreshness::Unknown);
        assert_eq!(observed.status.current(), None);
    }

    #[test]
    fn inventory_only_kpm_is_live_without_claiming_hook_status() {
        let dir = tempfile::tempdir().unwrap();
        let kernel = detect(&dir.path().join("missing-ctl"), dir.path());
        let observed = combine_runtime(
            kernel,
            Some(KpmRuntimeObservation::Present(Err(
                "no status adapter".into()
            ))),
        );
        assert!(observed.conflict_excluded);
        assert_eq!(observed.status.freshness(), ObservationFreshness::Current);
        assert_eq!(observed.status.current(), Some(NativeBackend::Kpm));
        assert_eq!(observed.status.status(), None);
        assert_eq!(
            observed.status.kpm_observation_error.as_deref(),
            Some("no status adapter")
        );
    }

    #[test]
    fn detects_the_live_builtin_backend_and_installed_modules() {
        let dir = tempfile::tempdir().unwrap();
        let ctl = write_status(dir.path(), "4"); // 0x4 == Builtin
        let modules = dir.path().join("modules");
        fs::create_dir_all(modules.join("vpnhide_builtin")).unwrap();
        fs::create_dir_all(modules.join("vpnhide_zygisk")).unwrap();

        let status = detect(&ctl, &modules);
        assert_eq!(status.current(), Some(NativeBackend::Builtin));
        assert_eq!(
            status.installed,
            vec![NativeBackend::Builtin, NativeBackend::Zygisk]
        );
    }

    #[test]
    fn absent_node_is_no_active_backend() {
        let dir = tempfile::tempdir().unwrap();
        let status = detect(&dir.path().join("nope"), &dir.path().join("modules"));
        assert_eq!(status.current(), None);
        assert!(status.installed.is_empty());
    }

    #[test]
    fn foreign_owner_is_not_one_of_ours() {
        let dir = tempfile::tempdir().unwrap();
        let ctl = write_status(dir.path(), "99"); // unknown backend id
        let status = detect(&ctl, &dir.path().join("modules"));
        assert_eq!(
            status.current(),
            None,
            "a foreign live backend is never mapped to ours"
        );
    }
}
