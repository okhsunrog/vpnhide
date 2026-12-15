//! Boot-time policy apply without the APK (core-2.0 step 5).
//!
//! After journal fence/reconcile on load, boot re-applies Native/Ports from the
//! durable canonical config when production env enables those writers. Missing
//! config and Held Unknown ops are **explicit recovery conditions**, not silent
//! success.

use std::fs;
use std::path::Path;
use std::time::Duration;

use vpnhide_core_rpc::{BaseRef, OperationId, PhaseOutcome, PortsSource, SubmitError};

use crate::server::CoreState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootApplyStatus {
    /// No durable config — nothing to apply; diagnosable, not an error crash.
    NoIntent,
    /// Prior Unknown still Held — refuse blind re-dispatch.
    HeldUnknown,
    /// The requested boot work completed.
    Applied,
    /// Admitted but settled FailedKnown / Unknown / incomplete.
    AppliedWithFailure { settled: PhaseOutcome },
    /// At least one family was not confirmed. Typed details stay in Runtime.
    PortsIncomplete,
    /// Admission refused.
    Refused { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootApplyReport {
    pub status: BootApplyStatus,
    pub op: Option<OperationId>,
    pub detail: String,
}

impl BootApplyReport {
    pub fn is_applied_ok(&self) -> bool {
        matches!(self.status, BootApplyStatus::Applied)
    }

    /// Write a small status file for `logcat`/module diagnostics.
    pub fn write_status_file(&self, path: &Path) {
        let boot_id = std::fs::read_to_string(crate::native_boot::BOOT_ID_PATH)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        let body = format!(
            "status={:?}\nboot_id={boot_id}\nop={:?}\ndetail={}\n",
            self.status,
            self.op.map(|o| o.0),
            self.detail.replace('\n', " ")
        );
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, body);
    }
}

/// How long the first boot Ports pass waits for netd's `bw_OUTPUT` chain.
pub const NETD_WAIT: Duration = Duration::from_secs(60);
/// netd may rebuild its chains once more after the first pass; re-apply after this.
pub const PORTS_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Production startup waits off the command writer before selecting/loading.
/// Reads and recovery remain available while PM retries; after readiness startup
/// enters the existing single-writer/journal path and then applies current intent.
pub fn run_boot_with_native(
    state: &CoreState,
    native: Option<(crate::native_boot::NativeEnv, u64)>,
) -> BootApplyReport {
    crate::alog::info("boot: waiting for PackageManager before native selection");
    vpnhide_activator::wait_for_package_manager();
    if let Some((env, epoch)) = &native
        && let Err(reason) = state.adopt_install_handoff(env, *epoch)
    {
        let report = BootApplyReport {
            status: BootApplyStatus::Refused {
                reason: reason.clone(),
            },
            op: None,
            detail: format!("Install handoff unverified: {reason}"),
        };
        report.write_status_file(&default_boot_status_path());
        return report;
    }
    if let Err(error) = state.prepare_boot_self_targets() {
        let report = BootApplyReport {
            status: BootApplyStatus::Refused {
                reason: format!("{error:?}"),
            },
            op: None,
            detail: "Core self-target preparation did not confirm; no backend was started".into(),
        };
        report.write_status_file(&default_boot_status_path());
        return report;
    }
    if let Some((mut env, epoch)) = native {
        if let Err(reason) = state.reconcile_maintenance_for_boot(epoch) {
            let report = BootApplyReport {
                status: BootApplyStatus::Refused {
                    reason: reason.clone(),
                },
                op: None,
                detail: format!("Core replacement unverified: {reason}"),
            };
            report.write_status_file(&default_boot_status_path());
            return report;
        }
        match state.bind_projection_for_boot(&env, epoch) {
            Ok(proof) => env.withdrawal = proof,
            Err(reason) => {
                let report = BootApplyReport {
                    status: BootApplyStatus::Refused {
                        reason: reason.clone(),
                    },
                    op: None,
                    detail: format!("Managed discovery generation unverified: {reason}"),
                };
                if state.ports_enabled()
                    && state.snapshot().maintenance_guard
                        == vpnhide_core_rpc::recovery::MaintenanceGuard::NativeUncertain
                {
                    return run_ports_passes(state, vec![report]);
                }
                report.write_status_file(&default_boot_status_path());
                return report;
            }
        }
        if let Err(reason) = state.prepare_projection_bootstrap(&env, epoch) {
            let report = BootApplyReport {
                status: BootApplyStatus::Refused {
                    reason: reason.clone(),
                },
                op: None,
                detail: format!("Managed loader bootstrap unconfirmed: {reason}"),
            };
            report.write_status_file(&default_boot_status_path());
            return report;
        }
        if state.loader().enabled()
            && let Err(reason) = state.loader().probe_worker()
        {
            crate::alog::info(&format!("boot: loader probe unverified: {reason}"));
        }
        state.start_native_boot(env, epoch);
    }
    let report = run_boot_passes(state, false);
    if let Err(reason) = state.prepare_backend_offer() {
        crate::alog::info(&format!("backend migration offer deferred: {reason}"));
    }
    report
}

/// The full boot sequence the activators used to run, now core's: wait (unbounded) for
/// PackageManager so uid projection is complete, deliver native config to this boot's
/// selected backend, then apply Ports once netd's chains exist and again at T+30 s.
/// Runs on its own thread; serving and observation continue meanwhile.
pub fn run_boot_passes(state: &CoreState, wait_for_pm: bool) -> BootApplyReport {
    let status_path = default_boot_status_path();
    if wait_for_pm {
        crate::alog::info("boot: waiting for PackageManager before applying policy");
        vpnhide_activator::wait_for_package_manager();
    }
    let native = state.native_enabled();
    let ports = state.ports_enabled();
    if !native && !ports {
        let report = no_writers(state);
        report.write_status_file(&status_path);
        crate::alog::info(&format!("boot: {:?} {}", report.status, report.detail));
        return report;
    }
    let mut reports = Vec::new();
    if native {
        reports.push(reapply_native(state));
        combine(&reports).write_status_file(&status_path);
    }
    if ports {
        return run_ports_passes(state, reports);
    }
    combine(&reports)
}

fn run_ports_passes(state: &CoreState, mut reports: Vec<BootApplyReport>) -> BootApplyReport {
    let status_path = default_boot_status_path();
    let ready = crate::ports::wait_for_netd(NETD_WAIT);
    if !ready {
        crate::alog::info("boot: netd bw_OUTPUT not present after 60 s; applying Ports anyway");
    }
    reports.push(reapply_ports(state, PortsSource::Boot, Some(ready)));
    combine(&reports).write_status_file(&status_path);
    std::thread::sleep(PORTS_RETRY_DELAY);
    let retry = reapply_ports(state, PortsSource::BootRetry, None);
    // The safety pass supersedes the first Ports pass in the status file.
    reports.pop();
    reports.push(retry);
    let report = combine(&reports);
    report.write_status_file(&status_path);
    crate::alog::info(&format!("boot: {:?} {}", report.status, report.detail));
    report
}

/// Worst status wins; details are joined in pass order.
fn combine(reports: &[BootApplyReport]) -> BootApplyReport {
    let worst = reports
        .iter()
        .find(|r| {
            !matches!(
                r.status,
                BootApplyStatus::Applied | BootApplyStatus::NoIntent
            )
        })
        .or_else(|| {
            reports
                .iter()
                .find(|r| r.status == BootApplyStatus::Applied)
        })
        .or_else(|| reports.first());
    BootApplyReport {
        status: worst.map_or(BootApplyStatus::NoIntent, |r| r.status.clone()),
        op: worst.and_then(|r| r.op),
        detail: reports
            .iter()
            .map(|r| r.detail.as_str())
            .collect::<Vec<_>>()
            .join("; "),
    }
}

fn no_writers(state: &CoreState) -> BootApplyReport {
    let snapshot = state.snapshot();
    let status = if snapshot.startup_error.is_some() || snapshot.storage_fault.is_some() {
        BootApplyStatus::Refused {
            reason: "storage unavailable".into(),
        }
    } else if snapshot.config.is_none() {
        BootApplyStatus::NoIntent
    } else if snapshot.mutation_held {
        BootApplyStatus::HeldUnknown
    } else {
        BootApplyStatus::Applied
    };
    BootApplyReport {
        status,
        op: None,
        detail: "no runtime writers enabled".into(),
    }
}

pub(crate) fn reapply_ports(
    state: &CoreState,
    source: PortsSource,
    ready: Option<bool>,
) -> BootApplyReport {
    use vpnhide_core_rpc::ApplyState;
    let (status, detail) = match state.apply_ports_at_boot(source, ready) {
        Ok(None) => (BootApplyStatus::NoIntent, "no Ports work".to_owned()),
        Ok(Some(ports)) => {
            let status = if matches!(
                (ports.ipv4, ports.ipv6),
                (ApplyState::Applied(_), ApplyState::Applied(_))
            ) {
                BootApplyStatus::Applied
            } else {
                BootApplyStatus::PortsIncomplete
            };
            (
                status,
                format!(
                    "Ports {source:?} ipv4_error={:?} ipv6_error={:?}",
                    ports.ipv4.error(),
                    ports.ipv6.error()
                ),
            )
        }
        Err(SubmitError::Busy) if state.has_unknown_hold() => (
            BootApplyStatus::HeldUnknown,
            "Ports depend on an unresolved resource".into(),
        ),
        Err(error) => (
            BootApplyStatus::Refused {
                reason: format!("{error:?}"),
            },
            "Ports startup refused".into(),
        ),
    };
    BootApplyReport {
        status,
        op: None,
        detail,
    }
}

pub(crate) fn reapply_native(state: &CoreState) -> BootApplyReport {
    if !state.has_config() {
        return BootApplyReport {
            status: BootApplyStatus::NoIntent,
            op: None,
            detail: "no durable canonical config; boot apply skipped".into(),
        };
    }
    let revision = state.config_revision();
    let op = match state.issue_operation_id() {
        Ok(op) => op,
        Err(error) => {
            return BootApplyReport {
                status: BootApplyStatus::Refused {
                    reason: format!("{error:?}"),
                },
                op: None,
                detail: "could not allocate boot operation identity".into(),
            };
        }
    };
    match state.repair_native_at_boot(op, BaseRef { revision }) {
        Ok(_) => {
            let record = state.get_operation_record(op);
            let settled = record
                .as_ref()
                .and_then(|r| r.settled)
                .unwrap_or(PhaseOutcome::Unknown);
            let phases = record
                .as_ref()
                .map(|r| {
                    r.phases
                        .iter()
                        .map(|p| format!("{:?}={:?}", p.phase, p.outcome))
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            if settled == PhaseOutcome::Confirmed {
                BootApplyReport {
                    status: BootApplyStatus::Applied,
                    op: Some(op),
                    detail: format!("repair confirmed phases=[{phases}]"),
                }
            } else {
                BootApplyReport {
                    status: BootApplyStatus::AppliedWithFailure { settled },
                    op: Some(op),
                    detail: format!("repair settled={settled:?} phases=[{phases}]"),
                }
            }
        }
        Err(SubmitError::Unavailable) if state.has_unknown_hold() => BootApplyReport {
            status: BootApplyStatus::HeldUnknown,
            op: None,
            detail: "boot repair depends on a held resource; explicit recovery required".into(),
        },
        Err(SubmitError::Unavailable) => BootApplyReport {
            status: BootApplyStatus::NoIntent,
            op: None,
            detail: "RepairActivation unavailable (no config)".into(),
        },
        Err(e) => BootApplyReport {
            status: BootApplyStatus::Refused {
                reason: format!("{e:?}"),
            },
            op: None,
            detail: format!("boot repair refused: {e:?}"),
        },
    }
}

/// True when `VPNHIDE_BOOT_APPLY` is truthy (module service.sh sets this).
pub fn boot_apply_enabled() -> bool {
    match std::env::var("VPNHIDE_BOOT_APPLY") {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

pub fn default_boot_status_path() -> std::path::PathBuf {
    crate::ownership::owner_dir().join("boot_status")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publisher::Publisher;
    use std::sync::Mutex;
    use vpnhide_core_rpc::{CanonicalConfig, StateSnapshot};

    static ENV: Mutex<()> = Mutex::new(());

    #[test]
    fn no_config_is_explicit_no_intent() {
        let state = CoreState::new(Publisher::new(1, StateSnapshot::default()));
        let report = no_writers(&state);
        assert_eq!(report.status, BootApplyStatus::NoIntent);
    }

    #[test]
    fn no_writers_need_no_operation_identity() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("cfg.json");
        crate::config_file::write_atomic(&cfg, &CanonicalConfig::default()).unwrap();
        let state =
            CoreState::load(Publisher::new(1, StateSnapshot::default()), cfg, None).unwrap();
        let report = no_writers(&state);
        assert!(
            matches!(report.status, BootApplyStatus::Applied),
            "{report:?}"
        );
        assert!(report.op.is_none());
        assert!(state.snapshot().operations.is_empty());
        assert_eq!(state.issue_operation_id().unwrap(), OperationId(1));
    }

    #[test]
    fn boot_apply_env_gate() {
        let _g = ENV.lock().unwrap();
        unsafe { std::env::remove_var("VPNHIDE_BOOT_APPLY") };
        assert!(!boot_apply_enabled());
        unsafe { std::env::set_var("VPNHIDE_BOOT_APPLY", "1") };
        assert!(boot_apply_enabled());
        unsafe { std::env::remove_var("VPNHIDE_BOOT_APPLY") };
    }
}
