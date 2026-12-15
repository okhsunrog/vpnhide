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

use std::borrow::Cow;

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
pub(crate) fn resolve_uid_map<'a>(
    candidate: &CanonicalConfig,
    inventory: &'a crate::runtime::Inventory,
) -> Result<Cow<'a, PackageUidMap>, String> {
    if !has_ports_targets(candidate) {
        return Ok(Cow::Owned(PackageUidMap::default()));
    }
    if let Ok(path) = std::env::var(PORTS_PM_DUMP_ENV) {
        return std::fs::read_to_string(&path)
            .map(|text| Cow::Owned(parse_pm_packages(&text)))
            .map_err(|error| format!("ports UID dump unreadable ({path}): {error}"));
    }
    inventory.packages().map(Cow::Borrowed)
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
    // The result is published typed (`PortsApply` in PortsRuntime / specialized receipts);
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
    source: vpnhide_core_rpc::PortsSource,
    netd_ready: Option<bool>,
) -> (
    PhaseOutcome,
    PortsFamilyReport,
    vpnhide_core_rpc::PortsRuntime,
) {
    let (outcome, report, detail, mut runtime) = apply_projection(projection);
    crate::alog::info(&format!(
        "ports: {source:?} pass ipv4={:?} ipv6={:?} targets={}",
        report.ipv4, report.ipv6, report.target_count
    ));
    if projection.is_ok() {
        runtime.last_attempt = Some(vpnhide_core_rpc::PortsAttempt {
            source,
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
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;
    use std::{fs, path::Path};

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
            // The startup scan saw no modules. A newer observation must survive
            // a completely unrelated firewall publication.
            let env = crate::native_boot::NativeEnv::from_env(Some(root.join("missing"))).unwrap();
            state.install_native_boot(crate::native_boot::NativeBoot::no_backend(env, 12));
            state.publisher.update(|s| {
                s.runtime.native.observation.observed_freshness =
                    vpnhide_core_rpc::ObservationFreshness::Current;
                s.runtime.native.observation.installed = vec![vpnhide_core_rpc::NativeBackend::Kpm];
            });
            let observation = state.snapshot().runtime.native.observation;
            let first = reapply_ports(&state, PortsSource::Boot, Some(true));
            assert!(first.is_applied_ok() && first.op.is_none());
            assert_eq!(state.snapshot().runtime.native.observation, observation);
            let initial = state.snapshot().runtime.ports;
            assert!(matches!(initial.ipv4, ApplyState::Applied(_)));
            // netd may have flushed both chains without changing any input.
            fs::remove_file(&marker).unwrap();
            let retry = reapply_ports(&state, PortsSource::BootRetry, None);
            assert!(retry.is_applied_ok() && retry.op.is_none() && marker.exists());
            assert_eq!(
                initial.last_attempt.as_ref().unwrap().source,
                PortsSource::Boot
            );
            let retried = state.snapshot().runtime.ports;
            assert_eq!(initial.ipv4, retried.ipv4);
            assert_eq!(initial.ipv6, retried.ipv6);
            assert_eq!(retried.last_attempt.unwrap().source, PortsSource::BootRetry);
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
    fn package_change_survives_pm_outage_without_a_second_file_event() {
        use crate::{
            CoreState, Publisher,
            native_boot::{NativeBoot, NativeEnv, Selection},
            runtime::RuntimeWatch,
        };
        use vpnhide_core_rpc::{
            AppConfig, ApplyError, ApplyState, NativeBackend, NativeBootOutcome, NativeRole,
            ObservationFreshness, PortsRuntime, SelectionMode,
        };
        const STATUS: &str =
            "vpnhide 1 status\nbackend 0x4\nkver 0x60100\nhooks 0x3ff\nerror 0x0\n";
        // Keep the fake package service out of unrelated tests in this process.
        let Some(root) = std::env::var_os("VPNHIDE_UID_TEST_ROOT") else {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let _guard = test_env_lock();
            let mut paths = vec![root.to_owned()];
            paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env("VPNHIDE_UID_TEST_ROOT", root)
                .env("VPNHIDE_CORE_OWNER_DIR", root.join("native-owner"))
                .env("VPNHIDE_PORTS_OWNER_MARKER", root.join("owner"))
                .env(PORTS_ENV, "1")
                .env_remove(PORTS_PM_DUMP_ENV)
                .env("PATH", std::env::join_paths(paths).unwrap())
                .status()
                .unwrap();
            drop(_guard);
            assert!(status.success());
            return;
        };
        let root = Path::new(&root);
        dual_ok_stubs(root);
        for (bin, family) in [("iptables-restore", "v4"), ("ip6tables-restore", "v6")] {
            write_stub_bin(
                root,
                bin,
                &format!("#!/bin/sh\ncat >> '{}'\n", root.join(family).display()),
            );
        }
        let signal = root.join("packages.list");
        let dump = root.join("uids");
        let reads = root.join("reads");
        let ctl = root.join("ctl");
        let file = root.join("config.json");
        let journal = root.join("operations.json");
        write_stub_bin(
            root,
            "cmd",
            &format!(
                r#"#!/bin/sh
[ "$1 $2" = "package list" ] || exit 64
if [ "$3" = users ]; then
    echo 'UserInfo{{0:Owner:13}} running'
else
    echo read >> '{}'
    cat '{}'
fi
"#,
                reads.display(),
                dump.display()
            ),
        );
        let mut cfg = CanonicalConfig::default();
        cfg.apps.insert(
            "org.example.one".into(),
            AppConfig {
                ports: true,
                native: NativeRole {
                    enabled: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        config_file::write_atomic(&file, &cfg).unwrap();
        let install = |uid| {
            fs::write(
                &dump,
                format!(
                    "package:dev.okhsunrog.vpnhide uid:10123\npackage:org.example.one uid:{uid}\n"
                ),
            )
            .unwrap()
        };
        install(10101);
        fs::write(&signal, "old").unwrap();
        fs::write(&ctl, STATUS).unwrap();
        let state = CoreState::load_with_journal(
            Publisher::new(44, Default::default()),
            file,
            Some(journal.clone()),
            Some(ctl.clone()),
        )
        .unwrap();
        let original_journal = fs::read(&journal).unwrap();
        let mut boot = NativeBoot::no_backend(NativeEnv::from_env(Some(ctl.clone())).unwrap(), 44);
        let backend = NativeBackend::Builtin;
        let mode = SelectionMode::Adopted;
        boot.selection = Some(Selection {
            backend,
            mode,
            filesystem_hiding: None,
        });
        boot.status.outcome = NativeBootOutcome::Selected {
            backend,
            mode,
            filesystem_hiding: None,
        };
        boot.status.live = vec![backend];
        state.install_native_boot(boot);
        assert_eq!(
            state
                .snapshot()
                .runtime
                .native
                .observation
                .observed_freshness,
            ObservationFreshness::Never
        );
        let observed = crate::backend::detect(&ctl, root);
        assert_eq!(observed.active, Some(backend));
        state
            .publisher
            .update(|s| s.runtime.native.observation = observed);
        let mut watch = RuntimeWatch::default();
        let mut tick = || {
            let snapshot = state.snapshot();
            let changes = watch.sample_at(&snapshot, &signal);
            state.reconcile_observation(snapshot, changes).unwrap();
        };
        let log = || ["v4", "v6"].map(|name| fs::read_to_string(root.join(name)).unwrap());
        let inventory_reads = || fs::read_to_string(&reads).unwrap().lines().count();
        tick();
        state
            .reconcile_observation(
                state.snapshot(),
                crate::runtime::Changes {
                    packages: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let original = log();
        assert!(original.iter().all(|rules| rules.contains("10101")));
        assert!(fs::read_to_string(&ctl).unwrap().contains("2775"));
        assert_eq!(inventory_reads(), 1);
        fs::write(&ctl, STATUS).unwrap(); // emulate reading status from the same inode
        fs::remove_file(&dump).unwrap();
        fs::write(root.join("new"), "replacement").unwrap();
        fs::rename(root.join("new"), &signal).unwrap();
        tick();
        let missing = state.snapshot().runtime;
        assert_eq!(
            missing.native.policy(),
            ApplyState::Unavailable(ApplyError::PackageInventory)
        );
        assert_eq!(
            missing.ports,
            PortsRuntime::both(ApplyState::Unavailable(ApplyError::PackageInventory))
        );
        let revision = state.publisher.current().revision;
        // An incomplete user profile also cannot replace working rules.
        fs::write(&dump, "package:org.example.one uid:10222\n").unwrap();
        tick();
        assert_eq!(state.publisher.current().revision, revision);
        assert_eq!(inventory_reads(), 3);
        assert_eq!(log(), original);
        assert_eq!(fs::read_to_string(&ctl).unwrap(), STATUS);
        // Only PM becomes readable. Never touch packages.list or issue another Save.
        install(10222);
        tick();
        let recovered = log();
        for (before, after) in original.iter().zip(&recovered) {
            let added = after.strip_prefix(before).unwrap();
            assert!(
                added.contains("10222") && !added.contains("10101"),
                "new UID never installed: {added:?}"
            );
        }
        let wire = fs::read_to_string(&ctl).unwrap();
        assert!(wire.contains("27ee") && !wire.contains("2775"), "{wire}");
        tick();
        let settled = state.snapshot();
        assert_eq!(log(), recovered);
        assert_eq!(
            inventory_reads(),
            4,
            "a successful retry must disarm itself"
        );
        assert!(matches!(
            settled.runtime.native.policy(),
            ApplyState::Applied(_)
        ));
        assert!(matches!(settled.runtime.ports.ipv4, ApplyState::Applied(_)));
        assert!(matches!(settled.runtime.ports.ipv6, ApplyState::Applied(_)));
        assert_eq!(settled.config_revision, 1);
        assert!(settled.operations.is_empty());

        // Losing the Native observation during the next package change must
        // not block Ports or require yet another change to recover Native.
        fs::write(&ctl, STATUS).unwrap();
        state.publisher.update(|s| {
            s.runtime.native.observation = vpnhide_core_rpc::NativeObservation {
                observed_freshness: ObservationFreshness::Unknown,
                ..Default::default()
            };
        });
        install(10333);
        fs::write(root.join("next"), "another package update").unwrap();
        fs::rename(root.join("next"), &signal).unwrap();
        tick();
        assert_eq!(
            state.snapshot().runtime.native.policy(),
            ApplyState::Unavailable(ApplyError::NativeUnavailable)
        );
        assert_eq!(fs::read_to_string(&ctl).unwrap(), STATUS);
        let refreshed = log();
        assert!(refreshed.iter().all(|rules| rules.contains("10333")));
        let observed = crate::backend::detect(&ctl, root);
        state
            .publisher
            .update(|s| s.runtime.native.observation = observed);
        tick();
        assert!(
            fs::read_to_string(&ctl)
                .unwrap()
                .contains(&format!("{:x}", 10333))
        );
        assert_eq!(refreshed, log());
        assert_eq!(state.config_revision(), 1);
        assert_eq!(fs::read(&journal).unwrap(), original_journal);
        state.shutdown();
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
        let inventory = crate::runtime::Inventory::default();
        let resolver = resolve_uid_map(&cfg, &inventory).unwrap();
        let rules = project(&cfg, &resolver).unwrap();
        assert_eq!(rules.target_count, 1);
        assert!(rules.ipv4.contains("10123"));
        assert!(!rules.ipv4.contains("10456"));
        unsafe { std::env::remove_var(PORTS_PM_DUMP_ENV) };
    }
}
