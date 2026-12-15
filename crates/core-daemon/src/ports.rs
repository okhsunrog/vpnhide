//! Ports phase (core-2.0 §11, step 3): core projects UID policy and applies
//! IPv4/IPv6 firewall rules directly, reusing the activator Ports implementation.
//!
//! Opt-in via [`PORTS_ENV`] (`VPNHIDE_PORTS=1`) — same isolation model as the
//! Native control node: the sandbox core never touches live iptables unless
//! production (or a test) opts in.
//!
//! Partial application is honest: IPv4 and IPv6 are independent restores. The
//! phase outcome is the worst of the two families; [`PortsFamilyReport`] on the
//! operation record carries both. An uncertain apply stays Unknown after restart:
//! chain/jump presence does not prove the intended policy was installed.

use std::path::Path;

use vpnhide_activator::{
    PackageUidMap, PortsApplyResult, PortsFamilyResult, PortsRuleset, apply_ports_rules_families,
    parse_canonical, parse_pm_packages, project_ports_with_resolver, write_ports_core_owner_marker,
};
use vpnhide_core_rpc::{CanonicalConfig, FamilyApplyOutcome, PhaseOutcome, PortsFamilyReport};

use crate::config_file;

fn has_ports_targets(cfg: &CanonicalConfig) -> bool {
    cfg.apps.values().any(|app| app.ports)
}

/// When set to a truthy value (`1`, `true`, `yes`), core includes Ports in the
/// operation plan and applies firewall rules.
pub const PORTS_ENV: &str = "VPNHIDE_PORTS";

/// Optional file of `cmd package list packages -U` output for host tests (skips live PackageManager).
pub const PORTS_PM_DUMP_ENV: &str = "VPNHIDE_PORTS_PM_DUMP";

pub fn ports_enabled_from_env() -> bool {
    match std::env::var(PORTS_ENV) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

fn map_family(r: PortsFamilyResult) -> FamilyApplyOutcome {
    match r {
        PortsFamilyResult::Confirmed => FamilyApplyOutcome::Confirmed,
        PortsFamilyResult::FailedKnown => FamilyApplyOutcome::FailedKnown,
        PortsFamilyResult::Unknown => FamilyApplyOutcome::Unknown,
    }
}

fn overall_phase(r: &PortsApplyResult) -> PhaseOutcome {
    match r.overall() {
        PortsFamilyResult::Confirmed => PhaseOutcome::Confirmed,
        PortsFamilyResult::FailedKnown => PhaseOutcome::FailedKnown,
        PortsFamilyResult::Unknown => PhaseOutcome::Unknown,
    }
}

pub fn to_family_report(r: &PortsApplyResult) -> PortsFamilyReport {
    PortsFamilyReport {
        ipv4: map_family(r.ipv4),
        ipv6: map_family(r.ipv6),
        target_count: r.target_count as u32,
    }
}

/// Resolve every Android profile before replacing any live rule. An unavailable
/// PackageManager is an error, never evidence that the target set is empty.
pub fn resolve_uid_map(candidate: &CanonicalConfig) -> Result<PackageUidMap, String> {
    if !has_ports_targets(candidate) {
        return Ok(PackageUidMap::default());
    }
    if let Ok(path) = std::env::var(PORTS_PM_DUMP_ENV) {
        return std::fs::read_to_string(&path)
            .map(|text| parse_pm_packages(&text))
            .map_err(|error| format!("ports UID dump unreadable ({path}): {error}"));
    }
    // Live `cmd package` waits up to a minute for PackageManager. Host/dev sandboxes
    // have no Android PM — skip rather than hang. Production Android has /system/bin/cmd.
    if !Path::new("/system/bin/cmd").is_file() {
        return Err("ports UID resolution unavailable (no Android PackageManager)".into());
    }
    PackageUidMap::from_pm().map_err(|error| format!("ports UID resolution failed: {error}"))
}

pub fn project(
    candidate: &CanonicalConfig,
    resolver: &PackageUidMap,
) -> Result<PortsRuleset, String> {
    let json = config_file::to_json_string(candidate);
    parse_canonical(&json)
        .map(|config| project_ports_with_resolver(&config, resolver))
        .map_err(|error| format!("ports projection failed: {error}"))
}

/// Apply projected rules and claim ownership.
pub fn apply(rules: &PortsRuleset) -> (PhaseOutcome, PortsFamilyReport) {
    let (outcome, report, _) = apply_detailed(rules);
    (outcome, report)
}

/// Like [`apply`], also returning a one-line detail (families plus the apply log tail)
/// for the published Ports status.
pub fn apply_detailed(rules: &PortsRuleset) -> (PhaseOutcome, PortsFamilyReport, String) {
    summarize(apply_ports_rules_families(rules))
}

fn summarize(result: PortsApplyResult) -> (PhaseOutcome, PortsFamilyReport, String) {
    // Claim ownership even on partial success so legacy uninstall cannot wipe
    // remnants core is responsible for.
    if (result.ipv4 == PortsFamilyResult::Confirmed
        || result.ipv6 == PortsFamilyResult::Confirmed
        || result.overall() == PortsFamilyResult::Unknown)
        && let Err(err) = write_ports_core_owner_marker()
    {
        eprintln!("core: failed to write ports owner marker: {err}");
    }
    let report = to_family_report(&result);
    // The result is published typed (`PortsApply` in the native boot status / receipts);
    // the 1.x `load_status`/`load_log` files are no longer written.
    let detail = format!("ipv4={:?} ipv6={:?}", report.ipv4, report.ipv6);
    let log = result.log.trim();
    let tail: String = {
        let chars: Vec<char> = log.chars().collect();
        chars[chars.len().saturating_sub(400)..].iter().collect()
    };
    let detail = if tail.is_empty() {
        detail
    } else {
        format!("{detail}; {}", tail.replace('\n', " | "))
    };
    (overall_phase(&result), report, detail)
}

/// Full Ports phase: resolve → project → apply.
pub fn run_ports_phase(candidate: &CanonicalConfig) -> (PhaseOutcome, PortsFamilyReport) {
    let (outcome, report, _) = run_ports_phase_detailed(candidate);
    (outcome, report)
}

/// [`run_ports_phase`] plus the published detail line.
pub fn run_ports_phase_detailed(
    candidate: &CanonicalConfig,
) -> (PhaseOutcome, PortsFamilyReport, String) {
    let projection = crate::runtime::PortsProjection::resolve(candidate);
    let (outcome, report, detail, _) = apply_projection(projection.as_ref());
    (outcome, report, detail)
}

/// Shared delivery for direct Saves, boot and specialized commands. Only
/// the latter need the legacy phase and family receipt.
pub(crate) fn deliver(
    projection: Result<&crate::runtime::PortsProjection, &crate::runtime::ProjectionFailure>,
    native: Option<&crate::operation::NativeBootHandle>,
    source: vpnhide_core_rpc::PortsSource,
    netd_ready: Option<bool>,
) -> (
    PhaseOutcome,
    PortsFamilyReport,
    vpnhide_core_rpc::PortsRuntime,
) {
    let (outcome, report, detail, runtime) = apply_projection(projection);
    crate::alog::info(&format!(
        "ports: {source:?} pass ipv4={:?} ipv6={:?} targets={}",
        report.ipv4, report.ipv6, report.target_count
    ));
    if let Some(native) = native {
        native
            .lock()
            .expect("native boot")
            .record_ports(vpnhide_core_rpc::PortsStatus {
                source,
                ipv4: report.ipv4,
                ipv6: report.ipv6,
                target_count: report.target_count,
                netd_ready,
                detail,
                at_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
    }
    (outcome, report, runtime)
}

fn apply_projection(
    projection: Result<&crate::runtime::PortsProjection, &crate::runtime::ProjectionFailure>,
) -> (
    PhaseOutcome,
    PortsFamilyReport,
    String,
    vpnhide_core_rpc::PortsRuntime,
) {
    match projection {
        Ok(prepared) => {
            let (outcome, report, detail) = summarize(prepared.apply());
            let runtime = prepared.delivery(&report);
            (outcome, report, detail, runtime)
        }
        Err(error) => (
            PhaseOutcome::FailedKnown,
            PortsFamilyReport {
                ipv4: FamilyApplyOutcome::NotAttempted,
                ipv6: FamilyApplyOutcome::NotAttempted,
                target_count: 0,
            },
            error.detail.clone(),
            vpnhide_core_rpc::PortsRuntime::both(vpnhide_core_rpc::ApplyState::Unavailable(
                error.reason,
            )),
        ),
    }
}

/// netd rebuilds its baseline chains during boot. Wait (at most `max` seconds) until
/// `bw_OUTPUT` exists before the first boot pass; true when it appeared.
pub fn wait_for_netd(max: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + max;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return false;
        }
        let ready = vpnhide_activator::output_with_timeout(
            std::process::Command::new("iptables").args(["-w", "5", "-L", "bw_OUTPUT", "-n"]),
            left.min(std::time::Duration::from_secs(10)),
        )
        .is_ok_and(|out| out.status.success());
        if ready {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Lock for tests that mutate PATH / VPNHIDE_PORTS* (process-global).
#[cfg(test)]
pub(crate) fn test_env_lock() -> std::sync::MutexGuard<'static, ()> {
    tests::PATH_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    // Host iptables stubs are process-global via PATH; serialize tests that mutate it.
    pub(crate) static PATH_LOCK: Mutex<()> = Mutex::new(());

    fn write_stub_bin(dir: &Path, name: &str, script: &str) {
        let path = dir.join(name);
        fs::write(&path, script).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
    }

    fn dual_ok_stubs(dir: &Path) {
        // iptables / ip6tables: -N always ok; -C fails then -I ok; -L ok
        let script = r#"#!/bin/sh
case "$*" in
  *"-C OUTPUT"*) exit 1 ;;
  *) exit 0 ;;
esac
"#;
        write_stub_bin(dir, "iptables", script);
        write_stub_bin(dir, "ip6tables", script);
        write_stub_bin(
            dir,
            "iptables-restore",
            "#!/bin/sh\ncat >/dev/null; exit 0\n",
        );
        write_stub_bin(
            dir,
            "ip6tables-restore",
            "#!/bin/sh\ncat >/dev/null; exit 0\n",
        );
    }

    fn ipv6_fail_stubs(dir: &Path) {
        dual_ok_stubs(dir);
        write_stub_bin(
            dir,
            "ip6tables-restore",
            "#!/bin/sh\ncat >/dev/null; exit 1\n",
        );
    }

    fn with_path<R>(dir: &Path, f: impl FnOnce() -> R) -> R {
        let _guard = PATH_LOCK.lock().unwrap();
        // SAFETY: serialized by PATH_LOCK; restored below.
        let old = std::env::var_os("PATH");
        let new_path = format!(
            "{}:{}",
            dir.display(),
            old.as_ref()
                .map(|s| s.to_string_lossy())
                .unwrap_or_default()
        );
        unsafe { std::env::set_var("PATH", &new_path) };
        let out = f();
        match old {
            Some(v) => unsafe { std::env::set_var("PATH", v) },
            None => unsafe { std::env::remove_var("PATH") },
        }
        out
    }

    #[test]
    fn boot_and_safety_pass_read_current_intent_without_receipts() {
        use crate::{
            CoreState, Publisher,
            boot::{BootApplyStatus, reapply_ports},
        };
        use vpnhide_core_rpc::{AppConfig, ApplyError, ApplyState, PortsSource};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        dual_ok_stubs(root);
        let marker = root.join("owner");
        let config = root.join("settings.json");
        let journal = root.join("operations.json");
        let dump = root.join("uids");
        let mut cfg = CanonicalConfig::default();
        cfg.apps.insert(
            "org.example.boot".into(),
            AppConfig {
                ports: true,
                ..Default::default()
            },
        );
        config_file::write_atomic(&config, &cfg).unwrap();
        fs::write(&dump, "package:org.example.boot uid:10101\n").unwrap();
        with_path(root, || {
            // SAFETY: with_path serializes changes to the process environment.
            unsafe {
                std::env::set_var(PORTS_ENV, "1");
                std::env::set_var(PORTS_PM_DUMP_ENV, &dump);
                std::env::set_var("VPNHIDE_PORTS_OWNER_MARKER", &marker);
            }
            let load = |epoch| {
                CoreState::load_with_journal(
                    Publisher::new(epoch, Default::default()),
                    config.clone(),
                    Some(journal.clone()),
                    None,
                )
                .unwrap()
            };
            let state = load(12);
            let original = fs::read(&journal).unwrap();
            let first = reapply_ports(&state, PortsSource::Boot, Some(true));
            assert!(first.is_applied_ok() && first.op.is_none());
            let initial = state.snapshot().runtime.ports;
            assert!(matches!(initial.ipv4, ApplyState::Applied(_)));
            // netd may have flushed both chains without changing any input.
            fs::remove_file(&marker).unwrap();
            let retry = reapply_ports(&state, PortsSource::BootRetry, None);
            assert!(retry.is_applied_ok() && retry.op.is_none() && marker.exists());
            assert_eq!(initial, state.snapshot().runtime.ports);
            // The delayed pass must resolve the new UID, not replay the first ruleset.
            fs::write(&dump, "package:org.example.boot uid:10222\n").unwrap();
            assert!(reapply_ports(&state, PortsSource::BootRetry, None).is_applied_ok());
            let updated = state.snapshot().runtime.ports;
            assert_ne!(updated.ipv4, initial.ipv4);
            assert_ne!(updated.ipv6, initial.ipv6);
            assert_eq!(fs::read(&journal).unwrap(), original);
            assert!(state.snapshot().operations.is_empty());
            state.shutdown();
            let restarted = load(13);
            assert_eq!(restarted.snapshot().runtime.ports, Default::default());
            ipv6_fail_stubs(root);
            let failed = reapply_ports(&restarted, PortsSource::Boot, Some(false));
            assert_eq!(failed.status, BootApplyStatus::PortsIncomplete);
            assert!(failed.op.is_none());
            let partial = restarted.snapshot().runtime.ports;
            assert_eq!(partial.ipv4, updated.ipv4);
            assert_eq!(
                partial.ipv6,
                ApplyState::Failed(ApplyError::FirewallRejected)
            );
            fs::remove_file(&dump).unwrap();
            fs::remove_file(&marker).unwrap();
            let missing = reapply_ports(&restarted, PortsSource::BootRetry, None);
            assert_eq!(missing.status, BootApplyStatus::PortsIncomplete);
            assert_eq!(
                restarted.snapshot().runtime.ports.ipv4,
                ApplyState::Unavailable(ApplyError::PackageInventory)
            );
            assert!(!marker.exists());
            assert_eq!(fs::read(&journal).unwrap(), original);
            assert_eq!(config_file::read(&config).unwrap(), Some(cfg));
            restarted.shutdown();
            unsafe {
                std::env::remove_var(PORTS_ENV);
                std::env::remove_var(PORTS_PM_DUMP_ENV);
                std::env::remove_var("VPNHIDE_PORTS_OWNER_MARKER");
            }
        });
    }

    #[test]
    fn uid_replacement_and_single_family_loss_reconcile_without_a_save() {
        use crate::{CoreState, Publisher, config_file, runtime::Changes};
        use vpnhide_core_rpc::{AppConfig, ApplyError, ApplyState};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        dual_ok_stubs(root);
        for (bin, family) in [("iptables-restore", "v4"), ("ip6tables-restore", "v6")] {
            write_stub_bin(
                root,
                bin,
                &format!("#!/bin/sh\ncat >> '{}'\n", root.join(family).display()),
            );
        }
        let mut cfg = CanonicalConfig::default();
        cfg.apps.insert(
            "org.example.one".into(),
            AppConfig {
                ports: true,
                ..Default::default()
            },
        );
        let file = root.join("config.json");
        config_file::write_atomic(&file, &cfg).unwrap();
        let dump = root.join("uids");
        fs::write(&dump, "package:org.example.one uid:10101\n").unwrap();
        with_path(root, || {
            // SAFETY: with_path serializes the environment for this fixture.
            unsafe {
                std::env::set_var(PORTS_ENV, "1");
                std::env::set_var(PORTS_PM_DUMP_ENV, &dump);
                std::env::set_var("VPNHIDE_PORTS_OWNER_MARKER", root.join("owner"));
            }
            let state = CoreState::load(Publisher::new(44, Default::default()), file.clone(), None)
                .unwrap();
            let refresh = |changes| {
                state
                    .reconcile_observation(state.snapshot(), changes)
                    .unwrap()
            };
            let packages = || Changes {
                packages: true,
                ..Default::default()
            };
            refresh(packages());
            let first = state.snapshot();
            let content = |name: &str| fs::read_to_string(root.join(name)).unwrap();
            let v4 = content("v4");
            let v6 = content("v6");
            assert!(v4.contains("10101"));
            refresh(packages());
            assert_eq!(content("v4"), v4);
            refresh(Changes {
                ipv6: true,
                ..Default::default()
            });
            assert_eq!(content("v4"), v4);
            assert_eq!(content("v6"), v6.repeat(2));
            fs::write(&dump, "package:org.example.one uid:10222\n").unwrap();
            refresh(packages());
            assert!(content("v4").contains("10222"));
            assert!(content("v6").contains("10222"));
            assert_ne!(first.runtime.ports, state.snapshot().runtime.ports);
            assert!(state.reconcile_observation(first, packages()).is_err());
            let installed = content("v4");
            fs::remove_file(&dump).unwrap();
            refresh(packages());
            assert_eq!(content("v4"), installed);
            assert_eq!(
                state.snapshot().runtime.ports.ipv4,
                ApplyState::Unavailable(ApplyError::PackageInventory)
            );
            assert_eq!(state.config_revision(), 1);
            assert_eq!(state.snapshot().config, Some(cfg));
            assert!(state.snapshot().operations.is_empty());
            state.shutdown();
            unsafe {
                std::env::remove_var(PORTS_ENV);
                std::env::remove_var(PORTS_PM_DUMP_ENV);
                std::env::remove_var("VPNHIDE_PORTS_OWNER_MARKER");
            }
        });
    }

    #[test]
    fn partial_ipv6_failure_reports_families_honestly() {
        let dir = tempfile::tempdir().unwrap();
        ipv6_fail_stubs(dir.path());
        let marker = dir.path().join("ports_owned");

        let (outcome, report) = with_path(dir.path(), || {
            // SAFETY: PATH_LOCK held by with_path.
            unsafe { std::env::set_var("VPNHIDE_PORTS_OWNER_MARKER", &marker) };
            let out = run_ports_phase(&CanonicalConfig::default());
            unsafe { std::env::remove_var("VPNHIDE_PORTS_OWNER_MARKER") };
            out
        });

        assert_eq!(outcome, PhaseOutcome::FailedKnown);
        assert_eq!(report.ipv4, FamilyApplyOutcome::Confirmed);
        assert_eq!(report.ipv6, FamilyApplyOutcome::FailedKnown);
        // Ownership claimed because ipv4 confirmed.
        assert!(marker.is_file());
    }

    #[test]
    fn both_families_ok_confirms() {
        let dir = tempfile::tempdir().unwrap();
        dual_ok_stubs(dir.path());
        let marker = dir.path().join("ports_owned");

        let (outcome, report) = with_path(dir.path(), || {
            unsafe { std::env::set_var("VPNHIDE_PORTS_OWNER_MARKER", &marker) };
            let out = run_ports_phase(&CanonicalConfig::default());
            unsafe { std::env::remove_var("VPNHIDE_PORTS_OWNER_MARKER") };
            out
        });

        assert_eq!(outcome, PhaseOutcome::Confirmed);
        assert_eq!(report.ipv4, FamilyApplyOutcome::Confirmed);
        assert_eq!(report.ipv6, FamilyApplyOutcome::Confirmed);
        assert!(marker.is_file());
    }

    #[test]
    fn failed_uid_scan_never_dispatches_firewall_mutations() {
        let dir = tempfile::tempdir().unwrap();
        let previous = dir.path().join("rules");
        fs::write(&previous, "previous protection").unwrap();
        for binary in [
            "iptables",
            "ip6tables",
            "iptables-restore",
            "ip6tables-restore",
        ] {
            write_stub_bin(
                dir.path(),
                binary,
                "#!/bin/sh\nprintf overwritten >\"$VPNHIDE_TEST_RULES\"\nexit 0\n",
            );
        }
        let mut cfg = CanonicalConfig::default();
        cfg.apps.insert(
            "com.example.app".into(),
            vpnhide_core_rpc::AppConfig {
                ports: true,
                ..Default::default()
            },
        );
        let (outcome, report, detail) = with_path(dir.path(), || {
            // SAFETY: process env is serialized by with_path's PATH_LOCK.
            unsafe {
                std::env::set_var(PORTS_PM_DUMP_ENV, dir.path().join("unreadable-pm"));
                std::env::set_var("VPNHIDE_TEST_RULES", &previous);
            }
            let result = run_ports_phase_detailed(&cfg);
            unsafe {
                std::env::remove_var(PORTS_PM_DUMP_ENV);
                std::env::remove_var("VPNHIDE_TEST_RULES");
            }
            result
        });
        assert_eq!(outcome, PhaseOutcome::FailedKnown);
        assert_eq!(report.ipv4, FamilyApplyOutcome::NotAttempted);
        assert_eq!(report.ipv6, FamilyApplyOutcome::NotAttempted);
        assert!(detail.contains("UID dump unreadable"));
        assert_eq!(fs::read_to_string(previous).unwrap(), "previous protection");
    }

    #[test]
    fn project_resolves_uids_from_pm_dump() {
        let _guard = PATH_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dump = dir.path().join("pm.txt");
        fs::write(
            &dump,
            "package:com.example.app uid:10123\npackage:com.other uid:10456\n",
        )
        .unwrap();
        unsafe { std::env::set_var(PORTS_PM_DUMP_ENV, &dump) };

        let mut cfg = CanonicalConfig::default();
        cfg.apps.insert(
            "com.example.app".into(),
            vpnhide_core_rpc::AppConfig {
                ports: true,
                ..Default::default()
            },
        );
        let resolver = resolve_uid_map(&cfg).unwrap();
        let rules = project(&cfg, &resolver).unwrap();
        assert_eq!(rules.target_count, 1);
        assert!(rules.ipv4.contains("10123"));
        assert!(!rules.ipv4.contains("10456"));
        unsafe { std::env::remove_var(PORTS_PM_DUMP_ENV) };
    }
}
