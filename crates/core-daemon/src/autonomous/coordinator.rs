//! One Core-owned bounded run. No network/VPN prerequisite, app-supplied root
//! path, shell command, per-open restart, or inference from worker-owned PASS.
use super::android_worker::START_BUDGET;
use super::boot_time::{BootDeadline, BootInstant};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::process::{self, ProcessIdentity};
use sha2::{Digest, Sha256};
#[cfg(test)]
use vpnhide_core_rpc::ObservedOwner;
use vpnhide_diagnostic_model::*;
use vpnhide_migration_policy::{APP_PACKAGE, has_self_target};

use super::framework_run::FrameworkRun;
use super::native_fixture::{FixtureCreateFailure, TunFixture};
use super::ports_fixture::{self, PortsRun};
use super::route_fixture::{RouteCleanupPlan, RouteFixture};
use crate::{CoreState, auth::PeerCred};
use vpnhide_diagnostic_model::framework::{FrameworkWorkerRequest, FrameworkWorkerTask};

mod native_worker;

const WORKER: &str = super::process::WORKER_PROCESS;
const NATIVE_BUDGET: Duration = Duration::from_secs(10);
const FRAMEWORK_BUDGET: Duration =
    Duration::from_millis(vpnhide_diagnostic_model::framework::FRAMEWORK_LEASE_MS);
const RUN_BUDGET: Duration = START_BUDGET
    .saturating_add(NATIVE_BUDGET)
    .saturating_add(FRAMEWORK_BUDGET);

fn trace(debug: bool, session: u64, stage: &str) {
    if debug && let Ok(now) = BootInstant::now().and_then(BootInstant::millis) {
        crate::alog::info(&format!(
            "diagnostics timing session={session} stage={stage} boot_ms={now}"
        ));
    }
}

// Never log the list itself. An incomplete ioctl row can come from either
// reader or from a control sample before or after the protected read.
fn trace_ifconf(session: u64, stage: &str, sample: &AddressMeasurement) {
    for reader in &sample.actors {
        let detail = match &reader.ifconf {
            Sample::Value(v) => format!(
                "before={} filled={} after={} record={}",
                v.size_before, v.used_bytes, v.size_after, v.record_bytes
            ),
            Sample::Error(error) => format!("error={error:?}"),
        };
        crate::alog::info(&format!(
            "diagnostics: ifconf session={session} stage={stage} reader={:?} {detail}",
            reader.actor
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkerIdentity {
    process: ProcessIdentity,
    uid: u32,
    zygote: ProcessIdentity,
    network_namespace: (u64, u64),
}
struct Active {
    session: u64,
    deadline: BootDeadline,
    run_deadline: BootDeadline,
    task: Option<DiagnosticWorkerTask>,
    worker: Option<WorkerIdentity>,
    report: Option<WorkerNativeReport>,
    native: Option<DiagnosticThreadIdentity>,
    finished: bool,
    framework: Option<Arc<Mutex<FrameworkRun>>>,
    ports: Option<Arc<Mutex<PortsRun>>>,
}

/// User 0 in the package inventory used for the last Native projection.
/// A Java-only run may have no such projection.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum WorkerPackage {
    #[default]
    Unobserved,
    Absent,
    Installed(u32),
}

impl WorkerPackage {
    fn pending(self, dir: &Path) -> bool {
        let owner = match fs::metadata(dir) {
            Ok(owner) => owner.uid(),
            // Report other I/O failures through the normal worker path.
            Err(error) => return error.kind() == io::ErrorKind::NotFound,
        };
        match self {
            Self::Unobserved => false,
            Self::Absent => true,
            Self::Installed(uid) => uid != owner,
        }
    }
}

#[derive(Default)]
struct Inner {
    app_dir: Option<PathBuf>,
    worker_package: WorkerPackage,
    next: u64,
    active: Option<Active>,
    last: Option<DiagnosticRun>,
    // A provider restart can replace Zygote without rebooting Android. Track
    // only the parent already authenticated at worker join, never other apps.
    last_zygote: Option<ProcessIdentity>,
    cancelled: bool,
    last_completed: Option<DiagnosticRun>,
    attempts: u8,
    retry_at: Option<BootDeadline>,
    pending_cleanup: Vec<NativeFixtureSpec>,
    pending_route_cleanup: Option<RouteCleanupPlan>,
    unidentified_cleanup: bool,
    pending_framework: Option<Arc<Mutex<FrameworkRun>>>,
}

impl Inner {
    fn zygote_changed(&self, proc_root: &Path) -> bool {
        self.last_zygote.is_some_and(|parent| {
            process::process_identity(proc_root, parent.pid).ok() != Some(parent)
        })
    }

    fn native_cleanup_can_be_rechecked(&self, confirmed: Option<bool>) -> bool {
        !self.unidentified_cleanup
            && match confirmed {
                Some(true) => true,
                Some(false) => {
                    !self.pending_cleanup.is_empty() || self.pending_route_cleanup.is_some()
                }
                None => false,
            }
    }
}

type Spawn = fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()>;
pub struct Coordinator {
    inner: Mutex<Inner>,
    changed: Condvar,
    monitoring: std::sync::atomic::AtomicBool,
    spawn: Spawn,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            changed: Condvar::new(),
            monitoring: std::sync::atomic::AtomicBool::new(false),
            spawn: |job| {
                std::thread::Builder::new()
                    .name("vpnhide-diagnostics".into())
                    .spawn(job)
                    .map(|_| ())
            },
        }
    }
}

fn hash(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn platform_identity() -> Option<String> {
    // APEX updates change the mounted manifest even if Android build fingerprint
    // is unchanged. Missing/unreadable platform evidence never supports proof reuse.
    let mut material = process::bounded_text(Path::new("/system/build.prop"), 128 * 1024)
        .ok()?
        .into_bytes();
    let apex = fs::File::open("/apex/com.android.tethering/apex_manifest.pb").ok()?;
    use std::io::Read;
    let mut manifest = Vec::new();
    apex.take(64 * 1024 + 1).read_to_end(&mut manifest).ok()?;
    if manifest.is_empty() || manifest.len() > 64 * 1024 {
        return None;
    }
    material.extend_from_slice(&manifest);
    Some(hash(material))
}
fn filesystem_enabled(config: &vpnhide_core_rpc::CanonicalConfig) -> bool {
    config
        .settings
        .optional_features
        .contains(vpnhide_activator::OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS)
}
fn policy_digest(snapshot: &vpnhide_core_rpc::StateSnapshot) -> String {
    // The worker exercises its own roles and Core's fixtures. Other apps'
    // policies and debug logging are not inputs to those observations.
    let policy = snapshot
        .config
        .as_ref()
        .map(|config| (config.apps.get(APP_PACKAGE), filesystem_enabled(config)));
    hash(serde_json::to_vec(&policy).expect("self-test policy codec"))
}

fn context_digests(snapshot: &vpnhide_core_rpc::StateSnapshot) -> (String, String) {
    let native = &snapshot.runtime.native;
    let backend = &native.observation;
    // KPM read errors are reported separately. They do not withdraw a current
    // kernel observation. A confirmed conflict does affect attribution.
    let boot = native.boot.as_ref().map(|boot| {
        (
            &boot.boot_id,
            boot.decided_epoch,
            boot.decided_at_ms,
            &boot.outcome,
            &boot.installed,
            &boot.live,
            &boot.staged,
            &boot.kmod,
            &boot.zygisk_targets,
            &boot.obsolete_modules,
            &boot.selection_evidence,
            &boot.selection_conflict,
        )
    });
    let runtime = (
        &backend.owner,
        native.selected(),
        matches!(
            native.policy(),
            vpnhide_core_rpc::ApplyState::Applied(_)
                | vpnhide_core_rpc::ApplyState::RestartRequired { .. }
                | vpnhide_core_rpc::ApplyState::Applying
        ),
        &backend.installed,
        boot,
    );
    // An equivalent successful reapply can have new receipt IDs and run dates.
    // Preserve failure and uncertainty so a failed reapply withdraws old proof.
    let apply_failures = snapshot.runtime.errors();
    (
        policy_digest(snapshot),
        hash(
            serde_json::to_vec(&(
                runtime,
                apply_failures,
                &snapshot.runtime.native.zygisk_revocation,
                &snapshot.held_resources,
                snapshot.mutation_held,
                &snapshot.startup_error,
                &snapshot.storage_fault,
            ))
            .expect("runtime codec"),
        ),
    )
}
/// Runs inside the same publication mutation as a policy/runtime change.
/// Read-only consumers cannot see a later Save with earlier evidence still current.
pub(crate) fn invalidate_published(snapshot: &mut vpnhide_core_rpc::StateSnapshot, epoch: u64) {
    if snapshot.autonomous_diagnostics.is_none() {
        snapshot.autonomous_assessment = None;
        return;
    }
    let (policy, runtime) = context_digests(snapshot);
    if let Some(run) = snapshot.autonomous_diagnostics.as_mut() {
        run.stale |= run.fingerprint.core_epoch != epoch
            || run.fingerprint.policy_sha256 != policy
            || run.fingerprint.runtime_sha256 != runtime;
        snapshot.autonomous_assessment = Some(run.assessment());
    }
}

fn publish_completion(state: &CoreState, mut run: DiagnosticRun) -> DiagnosticRun {
    state.publisher.update(|snapshot| {
        // An observer may have revoked this run while measurements were in
        // flight, even if the context has returned to its original value.
        run.stale |= snapshot
            .autonomous_diagnostics
            .as_ref()
            .is_some_and(|published| published.session == run.session && published.stale);
        snapshot.autonomous_diagnostics = Some(run.clone());
    });
    run
}

fn fingerprint(
    state: &CoreState,
    snapshot: &vpnhide_core_rpc::StateSnapshot,
) -> DiagnosticFingerprint {
    let (policy_sha256, runtime_sha256) = context_digests(snapshot);
    let boot_id = process::bounded_text(Path::new(crate::native_boot::BOOT_ID_PATH), 128)
        .unwrap_or_default()
        .trim()
        .to_owned();
    DiagnosticFingerprint {
        boot_id,
        core_epoch: state.publisher.epoch(),
        policy_sha256,
        runtime_sha256,
        platform_sha256: platform_identity(),
    }
}
fn plan(snapshot: &vpnhide_core_rpc::StateSnapshot) -> DiagnosticPlan {
    plan_with_platform(
        snapshot,
        super::environment::framework(),
        super::environment::sdk(),
    )
}
fn plan_with_platform(
    snapshot: &vpnhide_core_rpc::StateSnapshot,
    framework: FrameworkCoverage,
    android_sdk: Option<u32>,
) -> DiagnosticPlan {
    let native = snapshot.runtime.native.selected().map_or_else(
        || {
            if matches!(
                snapshot.runtime.native.state(),
                vpnhide_core_rpc::NativeState::Inactive(
                    vpnhide_core_rpc::InactiveReason::NoBackend
                )
            ) {
                NativeCoverage::Absent
            } else {
                NativeCoverage::Unknown
            }
        },
        NativeCoverage::Backend,
    );
    DiagnosticPlan::for_context(DiagnosticContext {
        native,
        framework,
        android_sdk,
        filesystem: snapshot.config.as_ref().is_some_and(filesystem_enabled),
    })
}
fn namespace_identity(path: &Path) -> Result<(u64, u64), DiagnosticError> {
    let metadata = fs::metadata(path).map_err(|_| DiagnosticError::WrongProcess)?;
    Ok((metadata.dev(), metadata.ino()))
}
fn shared_network_namespace(root: &Path, pid: u32) -> Result<(u64, u64), DiagnosticError> {
    let ours = namespace_identity(&root.join("self/ns/net"))?;
    let worker = namespace_identity(&root.join(pid.to_string()).join("ns/net"))?;
    if ours != worker {
        return Err(DiagnosticError::WrongProcess);
    }
    Ok(ours)
}

fn worker_identity(
    root: &Path,
    dir: &Path,
    peer: PeerCred,
) -> Result<WorkerIdentity, DiagnosticError> {
    // Re-resolve owner on each call: reinstall and data replacement cannot reuse
    // an earlier admitted UID. SO_PEERCRED is retained by each connection.
    if peer.uid < 10_000 || fs::metadata(dir).map(|m| m.uid()).ok() != Some(peer.uid) {
        return Err(DiagnosticError::WrongProcess);
    }
    let child = root.join(peer.pid.to_string());
    if fs::metadata(&child).map(|m| m.uid()).ok() != Some(peer.uid)
        || !process::bounded_text(&child.join("cmdline"), 512)
            .is_ok_and(|v| v.split('\0').next() == Some(WORKER))
    {
        return Err(DiagnosticError::WrongProcess);
    }
    let process =
        process::process_identity(root, peer.pid).map_err(|_| DiagnosticError::WrongProcess)?;
    let zygote =
        process::parent_zygote(root, process).map_err(|_| DiagnosticError::WrongProcess)?;
    Ok(WorkerIdentity {
        process,
        uid: peer.uid,
        zygote,
        network_namespace: shared_network_namespace(root, peer.pid)?,
    })
}
#[derive(Default)]
struct NativeEvidence {
    address_snapshot_unstable: bool,
    kernel_filters: Option<KernelFilterResult>,
    android_twin: Option<DiagnosticThreadIdentity>,
    zygisk: Option<ZygiskHeartbeat>,
    android_paths: AndroidPathDenials,
    bind_request_denied: bool,
    link_request_denial: Option<LinkRequestDenial>,
    routes: Option<ScopedRouteResult>,
    filesystem: Option<vpnhide_diagnostic_model::ScopedFilesystemResult>,
    sys_interfaces: Option<vpnhide_diagnostic_model::ScopedSysInterfaceResult>,
    proc_interfaces: Option<ScopedProcInterfaceResult>,
    addresses: Option<ScopedAddressResult>,
    native: Option<ScopedNativeResult>,
    binding: Option<ScopedBindResult>,
}
struct MeasurementFailure {
    transient: bool,
    evidence: NativeEvidence,
    failure: DiagnosticFailure,
    cleanup_confirmed: Option<bool>,
}

impl NativeEvidence {
    fn record(self, run: &mut DiagnosticRun) -> Option<ScopedNativeResult> {
        run.kernel_filters = self.kernel_filters;
        run.android_twin = self.android_twin;
        run.zygisk = self.zygisk;
        run.android_paths = self.android_paths;
        run.bind_request_denied = self.bind_request_denied;
        run.link_request_denial = self.link_request_denial;
        run.routes = self.routes;
        run.filesystem = self.filesystem;
        run.sys_interfaces = self.sys_interfaces;
        run.proc_interfaces = self.proc_interfaces;
        run.addresses = self.addresses;
        run.binding = self.binding;
        self.native
    }
}

fn transient_worker_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn diagnostic_io_failure(stage: DiagnosticStage, error: &io::Error) -> DiagnosticFailure {
    let kind = match error.kind() {
        io::ErrorKind::TimedOut => DiagnosticFailureKind::Timeout,
        io::ErrorKind::WouldBlock => DiagnosticFailureKind::Busy,
        io::ErrorKind::Interrupted => DiagnosticFailureKind::Cancelled,
        _ => DiagnosticFailureKind::Unavailable,
    };
    DiagnosticFailure {
        stage,
        kind,
        detail: error.to_string(),
    }
}

fn stage_label(stage: DiagnosticStage) -> &'static str {
    match stage {
        DiagnosticStage::Coordinator => "coordinator",
        DiagnosticStage::NativeFixture => "native fixture",
        DiagnosticStage::WorkerStart => "worker start",
        DiagnosticStage::NativeMeasurement => "native measurement",
        DiagnosticStage::FrameworkAndPorts => "framework",
        DiagnosticStage::Cleanup => "cleanup",
    }
}

fn retry_delay(
    attempts: u8,
    transient: bool,
    cleanup_recoverable: bool,
    current: bool,
    leaked: bool,
) -> Option<Duration> {
    if !transient || !cleanup_recoverable || !current || leaked {
        return None;
    }
    match attempts {
        1 => Some(Duration::from_secs(5)),
        2 => Some(Duration::from_secs(10)),
        _ => None,
    }
}

impl Coordinator {
    pub fn configure(&self, app_dir: PathBuf) {
        self.inner.lock().expect("diagnostic coordinator").app_dir = Some(app_dir);
    }

    pub(crate) fn projected_worker(&self, publisher: &crate::Publisher, uid: Option<u32>) {
        let next = uid.map_or(WorkerPackage::Absent, WorkerPackage::Installed);
        let mut inner = self.inner.lock().expect("diagnostic coordinator");
        let previous = std::mem::replace(&mut inner.worker_package, next);
        if previous != next && previous != WorkerPackage::Unobserved {
            // A reinstalled APK may read the previous owner's result before
            // the next run. Admission and completion both honor published stale.
            publisher.update_if_changed(|snapshot| {
                let Some(run) = &mut snapshot.autonomous_diagnostics else {
                    return false;
                };
                !std::mem::replace(&mut run.stale, true)
            });
        }
    }

    pub(crate) fn configured(&self) -> bool {
        self.inner
            .lock()
            .expect("diagnostic coordinator")
            .app_dir
            .is_some()
    }
    /// Keep another fixture from starting while its recovery files are removed.
    pub(crate) fn while_idle<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        let inner = self.inner.try_lock().ok()?;
        if inner.active.is_some()
            || inner.pending_framework.is_some()
            || !inner.pending_cleanup.is_empty()
            || inner.pending_route_cleanup.is_some()
            || inner.unidentified_cleanup
        {
            return None;
        }
        Some(work())
    }
    pub fn cancel(&self) {
        self.inner.lock().expect("diagnostic coordinator").cancelled = true;
        self.changed.notify_all();
    }
    pub fn request(
        self: &Arc<Self>,
        state: Arc<CoreState>,
        force: bool,
    ) -> Result<DiagnosticRun, DiagnosticError> {
        self.reconcile_cleanup()?;
        // Android may publish PackageManager and deviceidle before it accepts
        // background services. The existing monitor will request the first run
        // after boot, without consuming a run ID or a fixture retry.
        if !super::android_worker::boot_completed() {
            return Err(DiagnosticError::Busy);
        }
        let snapshot = state.snapshot();
        if snapshot.startup_error.is_some()
            || snapshot.storage_fault.is_some()
            || snapshot.mutation_held
            || snapshot.runtime.native.observation.conflict()
            || !snapshot.operations_in_flight.is_empty()
            || snapshot.runtime.applying()
            || snapshot.runtime.native.boot.is_none()
            || !snapshot
                .config
                .as_ref()
                .is_some_and(|config| has_self_target(config, APP_PACKAGE))
        {
            return Err(DiagnosticError::Busy);
        }
        #[cfg(target_os = "android")]
        if self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .active
            .is_none()
        {
            FrameworkRun::recover_orphan(state.publisher.epoch())?;
        }
        let fingerprint = fingerprint(&state, &snapshot);
        let plan = plan(&snapshot);
        let mut inner = self.inner.lock().expect("diagnostic coordinator");
        if inner.app_dir.is_none() || inner.cancelled {
            return Err(DiagnosticError::Disabled);
        }
        if inner.active.is_none()
            && let Some(dir) = state.diagnostic_rule_dir()
        {
            RouteFixture::recover_rules(dir).map_err(|_| DiagnosticError::Busy)?;
            ports_fixture::recover(dir).map_err(|_| DiagnosticError::Busy)?;
        }
        let now = BootInstant::now().map_err(|_| DiagnosticError::Disabled)?;
        let published_stale = snapshot
            .autonomous_diagnostics
            .as_ref()
            .filter(|published| published.stale)
            .map(|published| published.session);
        if inner.active.is_none()
            && inner.zygote_changed(Path::new("/proc"))
            && let Some(last) = inner.last.as_mut()
        {
            last.stale = true;
        }
        if let Some(last) = inner.last.as_ref() {
            if inner.active.is_some() {
                return if last.fingerprint == fingerprint {
                    Ok(last.clone())
                } else {
                    Err(DiagnosticError::Busy)
                };
            }
            if !force
                && !last.stale
                && published_stale != Some(last.session)
                && last.fingerprint == fingerprint
                && last.plan == plan
                && inner.retry_at.is_none_or(|deadline| !deadline.expired(now))
            {
                // Retain a bounded partial/infrastructure receipt even without
                // a complete platform fingerprint. Cache eligibility differs from
                // actual condition changes; neither turns a partial run into PASS.
                return Ok(last.clone());
            }
        }
        // Android creates the data directory before registering the service.
        // Wait for the ordinary package observer to project this owner first.
        if inner
            .app_dir
            .as_deref()
            .is_some_and(|dir| inner.worker_package.pending(dir))
        {
            return Err(DiagnosticError::Busy);
        }
        if force
            || inner.last.as_ref().is_none_or(|last| {
                last.stale
                    || published_stale == Some(last.session)
                    || last.fingerprint != fingerprint
                    || last.plan != plan
            })
        {
            inner.attempts = 0;
        }
        let deadline = now
            .after(START_BUDGET)
            .map_err(|_| DiagnosticError::Disabled)?;
        let run_deadline = now
            .after(RUN_BUDGET)
            .map_err(|_| DiagnosticError::Disabled)?;
        inner.attempts = inner.attempts.saturating_add(1);
        inner.retry_at = None;
        inner.next = inner.next.checked_add(1).ok_or(DiagnosticError::Expired)?;
        let run = DiagnosticRun {
            kernel_filters: None,
            android_twin: None,
            zygisk: None,
            android_paths: Default::default(),
            bind_request_denied: false,
            link_request_denial: None,
            ports: None,
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            session: inner.next,
            fingerprint,
            plan,
            outcome: DiagnosticOutcome::Running,
            framework: None,
            stale: false,
        };
        inner.active = Some(Active {
            session: run.session,
            deadline,
            run_deadline,
            task: None,
            worker: None,
            report: None,
            native: None,
            finished: false,
            framework: None,
            ports: None,
        });
        inner.last_zygote = None;
        inner.last = Some(run.clone());
        state
            .publisher
            .update(|s| s.autonomous_diagnostics = Some(run.clone()));
        let coordinator = self.clone();
        let session = run.session;
        let worker_state = state.clone();
        (self.spawn)(Box::new(move || coordinator.execute(worker_state, session))).map_err(
            |_| {
                inner.active = None;
                inner.last.as_mut().expect("run reserved").outcome =
                    DiagnosticOutcome::Infrastructure {
                        failure: DiagnosticFailure {
                            stage: DiagnosticStage::Coordinator,
                            kind: DiagnosticFailureKind::Unavailable,
                            detail: "diagnostic thread unavailable".into(),
                        },
                        native: None,
                        cleanup_confirmed: None,
                    };
                state
                    .publisher
                    .update(|s| s.autonomous_diagnostics = inner.last.clone());
                DiagnosticError::Disabled
            },
        )?;
        Ok(run)
    }
    fn execute(&self, state: Arc<CoreState>, session: u64) {
        let debug = state.snapshot().config.is_some_and(|config| config.debug);
        trace(debug, session, "run_start");
        let result = self.measure(&state, session);
        let (framework, ports) = self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .active
            .as_ref()
            .map(|active| (active.framework.clone(), active.ports.clone()))
            .unwrap_or_default();
        let ports = ports.map(|run| run.lock().expect("Ports run").cleanup(debug));
        let pending_framework = framework.clone();
        let framework = framework.map(|run| run.lock().expect("framework run").cleanup());
        trace(debug, session, "framework_cleanup_done");
        if framework.as_ref().is_some_and(|(_, clean)| !clean) {
            self.inner
                .lock()
                .expect("diagnostic coordinator")
                .pending_framework = pending_framework;
        }
        let current = fingerprint(&state, &state.snapshot());
        let mut inner = self.inner.lock().expect("diagnostic coordinator");
        if inner.active.as_ref().is_none_or(|a| a.session != session) {
            return;
        }
        let active = inner.active.take().expect("checked session");
        inner.last_zygote = active.worker.map(|worker| worker.zygote);
        let zygote_changed = inner.zygote_changed(Path::new("/proc"));
        // Reserving a retry is not admission. request() still rechecks every
        // pending interface, route and receipt before it can spend the attempt.
        let cleanup_recoverable =
            result.as_ref().err().is_none_or(|failure| {
                inner.native_cleanup_can_be_rechecked(failure.cleanup_confirmed)
            }) && framework.as_ref().is_none_or(|(_, clean)| *clean)
                && ports.as_ref().is_none_or(|result| {
                    !result
                        .controls
                        .contains(&ControlFailure::CleanupUnconfirmed)
                });
        let transient = match &result {
            Ok(evidence) => evidence.address_snapshot_unstable,
            Err(failure) => failure.transient,
        } || framework.as_ref().is_some_and(|(result, _)| {
            result.failures.iter().any(|failure| failure.reason == vpnhide_diagnostic_model::framework::FrameworkControlFailure::ProbeUnavailable)
        });
        let Some(run) = inner.last.as_mut() else {
            return;
        };
        run.outcome = match result {
            Ok(evidence) => DiagnosticOutcome::Finished {
                native: evidence.record(run),
            },
            Err(failure) => DiagnosticOutcome::Infrastructure {
                failure: failure.failure,
                native: failure.evidence.record(run),
                cleanup_confirmed: failure.cleanup_confirmed,
            },
        };
        if let Some((framework, _)) = framework {
            run.record_framework(framework);
        }
        if let Some(ports) = ports {
            run.record_ports(ports);
        }
        // Do not reattribute a run if policy, runtime or platform changed.
        // Retain its evidence as stale rather than rewriting its fingerprint.
        if zygote_changed || run.fingerprint != current || run.plan != plan(&state.snapshot()) {
            run.stale = true;
        }
        let run = publish_completion(&state, run.clone());
        if let Some(delay) = retry_delay(
            inner.attempts,
            transient,
            cleanup_recoverable,
            !run.stale,
            run.assessment().verdict() == vpnhide_diagnostic_model::DiagnosticVerdict::Leaked,
        ) {
            inner.retry_at = BootDeadline::from_now(delay).ok();
            if inner.retry_at.is_some() && debug {
                crate::alog::info(&format!(
                    "diagnostics: automatic retry scheduled after session={session} delay_ms={}",
                    delay.as_millis()
                ));
            }
        }
        if matches!(run.outcome, DiagnosticOutcome::Finished { .. }) {
            inner.last_completed = Some(run.clone());
        }
        inner.last = Some(run);
        self.changed.notify_all();
        trace(debug, session, "run_done");
    }
    fn measure(
        &self,
        state: &CoreState,
        session: u64,
    ) -> Result<NativeEvidence, Box<MeasurementFailure>> {
        let debug = state.snapshot().config.is_some_and(|config| config.debug);
        let plan = self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .last
            .as_ref()
            .expect("admitted run")
            .plan
            .clone();
        if !plan.required.iter().any(|check| check.native()) {
            let app_dir = self
                .inner
                .lock()
                .expect("diagnostic coordinator")
                .app_dir
                .clone();
            return self
                .collect_worker(
                    DiagnosticWorkerTask {
                        session,
                        core_epoch: state.publisher.epoch(),
                        native_collector: NativeCollector::NotRequired,
                        read_twin: false,
                        framework: plan.required.iter().any(|check| check.framework()),
                        fixture: None,
                        routes: None,
                    },
                    app_dir.as_deref(),
                    debug,
                )
                .map(|_| NativeEvidence::default())
                .map_err(|(stage, error)| {
                    Box::new(MeasurementFailure {
                        transient: transient_worker_error(&error),
                        evidence: NativeEvidence::default(),
                        failure: diagnostic_io_failure(stage, &error),
                        cleanup_confirmed: Some(true),
                    })
                });
        }
        trace(debug, session, "fixtures_start");
        let twin_collector = plan.context.native.twin_collector();
        // Keep both route interfaces present throughout the primary fixture's
        // negative, start, end and cleanup samples of the interface population.
        let mut routes = self.prepare_route_fixture(session, debug);
        let mut twin = None;
        let mut fixture = match (|| {
            if twin_collector.is_some() {
                twin = Some(TunFixture::create_twin(session)?);
            }
            TunFixture::create_detailed(session)
        })() {
            Ok(fixture) => fixture,
            Err(failure) => {
                let cleaned = self.remember_failed_setup(&failure);
                let twin_clean = twin.as_mut().is_none_or(|twin| {
                    let (_, cleanup) = twin.measure_cleanup();
                    self.remember_native_cleanup(&twin.spec, &cleanup)
                });
                let unavailable = NativeMeasurement::unavailable(ProbeError::Unsupported);
                let (_, route_cleaned) =
                    self.finish_route_fixture(routes, &unavailable, NativeCollector::NotRequired);
                return Err(Box::new(MeasurementFailure {
                    transient: transient_worker_error(&failure.error),
                    evidence: NativeEvidence::default(),
                    failure: diagnostic_io_failure(DiagnosticStage::NativeFixture, &failure.error),
                    cleanup_confirmed: if route_cleaned && twin_clean {
                        cleaned
                    } else {
                        Some(false)
                    },
                }));
            }
        };
        let app_dir = self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .app_dir
            .clone();
        // An unknown backend may still expose the signal to an ordinary app.
        // Its observations cannot establish positive coverage.
        let native_collector = twin_collector.unwrap_or(NativeCollector::AndroidWorker);
        // The UID-scoped rule fixture must exist before either native collector
        // reads it. Both collectors use the diagnostic application's identity.
        if let (Ok(fixture), Some(dir), Some(app_dir)) =
            (&mut routes, state.diagnostic_rule_dir(), app_dir.as_deref())
            && let Ok(owner) = fs::metadata(app_dir)
            && let Err(error) = fixture.enable_rules(dir, owner.uid())
            && debug
        {
            crate::alog::info(&format!(
                "diagnostics: rule fixture session={session} setup failed: {error}"
            ));
        }
        let route_spec = routes.as_ref().ok().map(|routes| &routes.spec);
        let kernel_samples = twin
            .as_ref()
            .filter(|_| native_collector == NativeCollector::CoreWorker)
            .and_then(|twin| {
                self.observe_kernel_twin(
                    app_dir.as_deref(),
                    &fixture.spec,
                    &twin.spec,
                    route_spec,
                    debug,
                )
            });
        let report = self.collect_worker(
            DiagnosticWorkerTask {
                session,
                core_epoch: state.publisher.epoch(),
                native_collector,
                read_twin: twin_collector == Some(NativeCollector::AndroidWorker),
                framework: plan.required.iter().any(|check| check.framework()),
                fixture: Some(fixture.spec.clone()),
                routes: routes.as_ref().ok().map(|fixture| fixture.spec.clone()),
            },
            app_dir.as_deref(),
            debug,
        );
        let worker_stage = report
            .as_ref()
            .err()
            .map_or(DiagnosticStage::FrameworkAndPorts, |(stage, _)| *stage);
        let report = report.map_err(|(_, error)| error);
        trace(debug, session, "worker_wait_done");
        let unavailable = NativeMeasurement::unavailable(ProbeError::Timeout);
        // All paths close AND read back cleanup before releasing the run slot.
        // Synthetic unavailable samples cannot establish hiding success.
        let spec = fixture.spec.clone();
        // Use the same accepted report on success and on a later Java timeout.
        let (android_report, collector) = self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .active
            .as_ref()
            .filter(|a| a.session == session)
            .map(|a| (a.report.clone(), a.native))
            .unwrap_or_default();
        let (protected, twin_sample) = match native_collector {
            NativeCollector::CoreWorker => (
                kernel_samples.as_ref().map(|s| &s.vpn),
                kernel_samples.as_ref().map(|s| &s.twin),
            ),
            NativeCollector::AndroidWorker => (
                android_report
                    .as_ref()
                    .and_then(WorkerNativeReport::measurement),
                android_report.as_ref().and_then(WorkerNativeReport::twin),
            ),
            NativeCollector::NotRequired => (None, None),
        };
        let protected = protected.unwrap_or(&unavailable);
        let (completion, twin_clean) = if let Some(twin) = &mut twin {
            let (completion, twin_clean) = fixture.finish_twin(
                native_collector,
                protected,
                twin,
                twin_sample.unwrap_or(&unavailable),
            );
            if !twin_clean {
                self.queue_native_cleanup(&twin.spec);
            }
            (completion, twin_clean)
        } else {
            (fixture.finish_observation(protected), true)
        };
        let mut address_snapshot_unstable = false;
        if !completion.addresses.complete() {
            for (stage, sample) in [
                ("negative", &fixture.negative),
                ("start", &fixture.root_start),
                ("protected", protected),
                ("end", &completion.root_end),
                ("cleanup", &completion.cleanup),
            ] {
                if let Some(addresses) = &sample.addresses {
                    address_snapshot_unstable |= addresses.ifconf_size_changed();
                    if debug {
                        trace_ifconf(session, stage, addresses);
                    }
                }
            }
        }
        let native_clean = self.remember_native_cleanup(&spec, &completion.cleanup) && twin_clean;
        let (routes, route_clean) = self.finish_route_fixture(routes, protected, native_collector);
        let android_twin = twin_sample.and(collector);
        let kernel_filters = kernel_samples.map(|samples| {
            KernelFilterResult::from_twin(
                samples.identity,
                samples.selinux_context,
                &completion.result,
                &completion.proc_interfaces,
                &routes,
            )
        });
        let cleaned = native_clean && route_clean;
        let evidence = NativeEvidence {
            address_snapshot_unstable,
            kernel_filters,
            android_twin,
            // Only the Zygisk plan assigns paired reads to Android. Retain
            // its context alongside the measurement even if Java fails later.
            zygisk: android_report
                .as_ref()
                .filter(|_| twin_collector == Some(NativeCollector::AndroidWorker))
                .and_then(WorkerNativeReport::zygisk),
            android_paths: completion.android_paths,
            bind_request_denied: completion.bind_request_denied,
            link_request_denial: completion.link_request_denial,
            routes: Some(routes),
            filesystem: Some(completion.filesystem),
            sys_interfaces: Some(completion.sys_interfaces),
            proc_interfaces: Some(completion.proc_interfaces),
            addresses: Some(completion.addresses),
            native: Some(completion.result),
            binding: Some(completion.binding),
        };
        match report {
            Ok(_) if cleaned => Ok(evidence),
            Ok(_) => Err(Box::new(MeasurementFailure {
                transient: false,
                evidence,
                failure: DiagnosticFailure {
                    stage: DiagnosticStage::Cleanup,
                    kind: DiagnosticFailureKind::CleanupUnconfirmed,
                    detail: if native_clean {
                        "route or rule fixture cleanup unconfirmed; diagnostic admission held"
                    } else {
                        "native fixture cleanup unconfirmed; diagnostic admission held"
                    }
                    .into(),
                },
                cleanup_confirmed: Some(false),
            })),
            Err(detail) => Err(Box::new(MeasurementFailure {
                transient: transient_worker_error(&detail),
                evidence,
                failure: diagnostic_io_failure(worker_stage, &detail),
                cleanup_confirmed: Some(cleaned),
            })),
        }
    }

    fn collect_worker(
        &self,
        task: DiagnosticWorkerTask,
        app_dir: Option<&Path>,
        debug: bool,
    ) -> Result<(), (DiagnosticStage, io::Error)> {
        let session = task.session;
        let mut worker_stage = DiagnosticStage::WorkerStart;
        let report = (|| -> io::Result<()> {
            let app_dir = app_dir.ok_or_else(|| io::Error::other("diagnostic adapter disabled"))?;
            trace(debug, session, "worker_prepare_start");
            super::android_worker::prepare_fresh(app_dir)?;
            trace(debug, session, "worker_prepare_done");
            let deadline = {
                let mut inner = self.inner.lock().expect("diagnostic coordinator");
                if inner.cancelled {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "diagnostic run cancelled",
                    ));
                }
                let active = inner
                    .active
                    .as_mut()
                    .filter(|a| a.session == session)
                    .ok_or_else(|| io::Error::other("diagnostic session expired"))?;
                if active.deadline.expired(BootInstant::now()?) {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Android diagnostic worker start deadline exceeded before dispatch",
                    ));
                }
                active.task = Some(task);
                active.deadline
            };
            trace(debug, session, "worker_launch_start");
            super::android_worker::launch(deadline)?;
            trace(debug, session, "worker_launch_done");
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            loop {
                let active = inner
                    .active
                    .as_ref()
                    .filter(|a| a.session == session)
                    .ok_or_else(|| io::Error::other("diagnostic session expired"))?;
                worker_stage = active.stage();
                if inner.cancelled {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "diagnostic run cancelled",
                    ));
                }
                if active.finished {
                    return active.report.as_ref().map(|_| ()).ok_or_else(|| {
                        io::Error::other("native worker finished without observation")
                    });
                }
                let Some(remaining) = active.deadline.wait_slice(BootInstant::now()?) else {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "Android diagnostic {} deadline exceeded",
                            stage_label(worker_stage)
                        ),
                    ));
                };
                inner = self
                    .changed
                    .wait_timeout(inner, remaining)
                    .expect("diagnostic wait")
                    .0;
            }
        })();
        report.map_err(|error| (worker_stage, error))
    }

    fn observe_kernel_twin(
        &self,
        app_dir: Option<&Path>,
        vpn: &NativeFixtureSpec,
        twin: &NativeFixtureSpec,
        routes: Option<&RouteFixtureSpec>,
        debug: bool,
    ) -> Option<super::kernel_worker::TwinMeasurements> {
        let owner = fs::symlink_metadata(app_dir?).ok()?;
        if !owner.is_dir() {
            return None;
        }
        let session = vpn.session;
        trace(debug, session, "kernel_twin_start");
        let result =
            super::kernel_worker::observe_twin(owner.uid(), owner.gid(), vpn, twin, routes);
        if debug {
            match &result {
                Ok(_) => trace(debug, session, "kernel_twin_collected"),
                Err(error) => crate::alog::info(&format!(
                    "diagnostics: kernel twin session={session}: {error}"
                )),
            }
        }
        result.ok()
    }

    fn queue_native_cleanup(&self, spec: &NativeFixtureSpec) {
        self.inner
            .lock()
            .expect("diagnostic coordinator")
            .pending_cleanup
            .push(spec.clone());
    }

    fn remember_native_cleanup(
        &self,
        spec: &NativeFixtureSpec,
        sample: &NativeMeasurement,
    ) -> bool {
        let clean = cleanup_confirmed(spec, sample);
        if !clean {
            self.queue_native_cleanup(spec);
        }
        clean
    }

    fn remember_failed_setup(&self, failure: &FixtureCreateFailure) -> Option<bool> {
        let clean = failure.cleanup.as_ref().map(|(_, clean)| *clean);
        if failure.resource_created && clean != Some(true) {
            if let Some((spec, _)) = &failure.cleanup {
                self.queue_native_cleanup(spec);
            } else {
                self.inner
                    .lock()
                    .expect("diagnostic coordinator")
                    .unidentified_cleanup = true;
            }
        }
        clean
    }

    // Route setup is independent of the DOWN interface fixture. A missing
    // route stimulus with clean setup still allows the other checks to run.
    fn prepare_route_fixture(&self, session: u64, debug: bool) -> Result<RouteFixture, bool> {
        RouteFixture::create_detailed(session).map_err(|failure| {
            if debug {
                crate::alog::info(&format!(
                    "diagnostics: route fixture session={session} cleanup_confirmed={} setup failed: {}",
                    failure.cleanup_confirmed, failure.error
                ));
            }
            if !failure.cleanup_confirmed {
                let mut inner = self.inner.lock().expect("diagnostic coordinator");
                if let Some(plan) = failure.cleanup_plan {
                    inner.pending_route_cleanup = Some(*plan);
                } else {
                    inner.unidentified_cleanup = true;
                }
            }
            failure.cleanup_confirmed
        })
    }

    fn finish_route_fixture(
        &self,
        fixture: Result<RouteFixture, bool>,
        protected: &NativeMeasurement,
        collector: NativeCollector,
    ) -> (ScopedRouteResult, bool) {
        let fixture = match fixture {
            Ok(fixture) => fixture,
            Err(cleaned) => {
                let failure = if cleaned {
                    ControlFailure::ProbeUnavailable
                } else {
                    ControlFailure::CleanupUnconfirmed
                };
                return (
                    ScopedRouteResult {
                        failures: vec![NativeControlIssue {
                            check: None,
                            reason: failure,
                        }],
                        ..Default::default()
                    },
                    cleaned,
                );
            }
        };
        let plan = fixture.cleanup_plan();
        let unavailable = RouteMeasurement::unavailable(ProbeError::Unsupported);
        let result = fixture.finish(protected.routes.as_ref().unwrap_or(&unavailable), collector);
        if !result.interfaces_clean {
            self.inner
                .lock()
                .expect("diagnostic coordinator")
                .pending_route_cleanup = Some(plan);
        }
        (result.result, result.interfaces_clean && result.rules_clean)
    }

    fn reconcile_cleanup(&self) -> Result<(), DiagnosticError> {
        let pending = self
            .inner
            .lock()
            .expect("diagnostic coordinator")
            .pending_framework
            .clone();
        if let Some(run) = pending {
            let (_, clean) = run.try_lock().map_err(|_| DiagnosticError::Busy)?.cleanup();
            if !clean {
                return Err(DiagnosticError::Busy);
            }
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            if inner
                .pending_framework
                .as_ref()
                .is_some_and(|r| Arc::ptr_eq(r, &run))
            {
                inner.pending_framework = None;
            }
        }
        let (pending, route) = {
            let inner = self.inner.lock().expect("diagnostic coordinator");
            if inner.unidentified_cleanup {
                return Err(DiagnosticError::Busy);
            }
            (
                inner.pending_cleanup.clone(),
                inner.pending_route_cleanup.clone(),
            )
        };
        for spec in pending {
            if !cleanup_confirmed(
                &spec,
                &vpnhide_checks::fixture::observe(&spec.interface.name),
            ) {
                return Err(DiagnosticError::Busy);
            }
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            inner.pending_cleanup.retain(|pending| pending != &spec);
        }
        if let Some(plan) = route {
            if !plan.observe_cleanup().1 {
                return Err(DiagnosticError::Busy);
            }
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            if inner.pending_route_cleanup.as_ref() == Some(&plan) {
                inner.pending_route_cleanup = None;
            }
        }
        Ok(())
    }
    /// Core polling observes effective-state changes; opening an APK screen never
    /// starts this supervisor. Infrastructure retries are bounded per fingerprint.
    pub fn monitor(self: &Arc<Self>, state: &Arc<CoreState>) {
        use std::sync::atomic::Ordering;
        if self.monitoring.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let inner = self.inner.lock().expect("diagnostic coordinator");
            // Core boot can dispatch its first run before starting this monitor.
            // Only recover a receipt when no live run can own it.
            if inner.active.is_none()
                && let Some(dir) = state.diagnostic_rule_dir()
            {
                let routes = RouteFixture::recover_rules(dir).map(drop);
                let ports = ports_fixture::recover(dir);
                if state.snapshot().config.is_some_and(|config| config.debug) {
                    for error in [routes, ports].into_iter().filter_map(Result::err) {
                        crate::alog::info(&format!(
                            "diagnostics: orphan rule cleanup deferred: {error}"
                        ));
                    }
                }
            }
        }
        let coordinator = self.clone();
        let weak = Arc::downgrade(state);
        let started = std::thread::Builder::new()
            .name("vpnhide-diagnostic-watch".into())
            .spawn(move || {
                loop {
                    let mut inner = coordinator.inner.lock().expect("diagnostic coordinator");
                    let until = Instant::now() + Duration::from_secs(5);
                    while !inner.cancelled && Instant::now() < until {
                        inner = coordinator
                            .changed
                            .wait_timeout(inner, until.saturating_duration_since(Instant::now()))
                            .expect("diagnostic monitor wait")
                            .0;
                    }
                    if inner.cancelled {
                        return;
                    }
                    drop(inner);
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let _ = coordinator.request(state, false);
                }
            });
        if let Err(error) = started {
            self.monitoring.store(false, Ordering::SeqCst);
            crate::alog::info(&format!("diagnostic monitor could not start: {error}"));
        }
    }
    pub fn join(&self, peer: PeerCred) -> Result<Option<DiagnosticWorkerTask>, DiagnosticError> {
        let mut inner = self.inner.lock().expect("diagnostic coordinator");
        let app_dir = inner.app_dir.as_ref().ok_or(DiagnosticError::Disabled)?;
        let identity = worker_identity(Path::new("/proc"), app_dir, peer)?;
        if inner.cancelled {
            return Err(DiagnosticError::Expired);
        }
        let Some(active) = inner.active.as_mut() else {
            return Ok(None);
        };
        let task = active.claim(
            identity,
            BootInstant::now().map_err(|_| DiagnosticError::Expired)?,
        )?;
        if task.is_some() {
            self.changed.notify_all();
        }
        Ok(task)
    }

    pub fn ports_step(
        &self,
        peer: PeerCred,
        request: PortsWorkerRequest,
        dir: Option<&Path>,
        debug: bool,
    ) -> Result<Option<PortsFixtureSpec>, DiagnosticError> {
        let run = {
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            let identity = worker_identity(
                Path::new("/proc"),
                inner.app_dir.as_ref().ok_or(DiagnosticError::Disabled)?,
                peer,
            )?;
            if inner.cancelled {
                return Err(DiagnosticError::Expired);
            }
            let active = inner.active.as_mut().ok_or(DiagnosticError::StaleSession)?;
            let task = active.task.as_ref().ok_or(DiagnosticError::StaleSession)?;
            if active.worker != Some(identity) {
                return Err(DiagnosticError::WrongProcess);
            }
            if task.session != request.session
                || task.core_epoch != request.core_epoch
                || active.finished
                || active.report.is_none()
            {
                return Err(DiagnosticError::StaleSession);
            }
            if !crate::ports::ports_enabled_from_env() {
                return Err(DiagnosticError::Disabled);
            }
            if active.ports.is_none() {
                if request.phase != PortsWorkerPhase::Prepared {
                    return Err(DiagnosticError::StaleSession);
                }
                let dir = dir.ok_or(DiagnosticError::Disabled)?;
                active.ports = Some(Arc::new(Mutex::new(PortsRun::new(
                    dir.to_path_buf(),
                    identity.uid,
                    active.deadline,
                ))));
            }
            active.ports.as_ref().expect("Ports run reserved").clone()
        };
        let mut run = run.try_lock().map_err(|_| DiagnosticError::Busy)?;
        run.step(request.phase, debug)
    }

    pub fn framework_step(
        &self,
        peer: PeerCred,
        request: FrameworkWorkerRequest,
        debug: bool,
    ) -> Result<Option<FrameworkWorkerTask>, DiagnosticError> {
        let framework = {
            let mut inner = self.inner.lock().expect("diagnostic coordinator");
            let identity = worker_identity(
                Path::new("/proc"),
                inner.app_dir.as_ref().ok_or(DiagnosticError::Disabled)?,
                peer,
            )?;
            if inner.cancelled {
                return Err(DiagnosticError::Expired);
            }
            let active = inner.active.as_mut().ok_or(DiagnosticError::StaleSession)?;
            let task = active.task.as_ref().ok_or(DiagnosticError::StaleSession)?;
            if !task.framework {
                return Err(DiagnosticError::Disabled);
            }
            if active
                .deadline
                .expired(BootInstant::now().map_err(|_| DiagnosticError::Expired)?)
            {
                return Err(DiagnosticError::Expired);
            }
            if active.worker != Some(identity) {
                return Err(DiagnosticError::WrongProcess);
            }
            if task.session != request.session
                || task.core_epoch != request.core_epoch
                || active.finished
                || active.report.is_none()
            {
                return Err(DiagnosticError::StaleSession);
            }
            if active.framework.is_none() {
                if request.phase
                    != vpnhide_diagnostic_model::framework::FrameworkWorkerPhase::Prepared
                {
                    return Err(DiagnosticError::StaleSession);
                }
                active.framework = Some(Arc::new(Mutex::new(FrameworkRun::new(
                    task,
                    (
                        identity.uid,
                        identity.process.pid,
                        identity.process.start_ticks,
                    ),
                    request.hook_sha256.clone(),
                    active.deadline,
                )?)));
            }
            active
                .framework
                .as_ref()
                .expect("framework reserved")
                .clone()
        };
        let mut framework = framework.try_lock().map_err(|_| DiagnosticError::Busy)?;
        framework.step(request, debug)
    }

    pub fn report(
        &self,
        peer: PeerCred,
        report: DiagnosticWorkerReport,
    ) -> Result<(), DiagnosticError> {
        let mut inner = self.inner.lock().expect("diagnostic coordinator");
        let app_dir = inner.app_dir.as_ref().ok_or(DiagnosticError::Disabled)?;
        let identity = worker_identity(Path::new("/proc"), app_dir, peer)?;
        let epoch = inner
            .last
            .as_ref()
            .ok_or(DiagnosticError::StaleSession)?
            .fingerprint
            .core_epoch;
        let active = inner.active.as_mut().ok_or(DiagnosticError::StaleSession)?;
        if active.task.as_ref().map(|task| task.native_collector)
            == Some(NativeCollector::AndroidWorker)
        {
            let admitted = active
                .native
                .as_ref()
                .ok_or(DiagnosticError::StaleSession)?;
            let thread =
                native_worker::thread_identity(Path::new("/proc"), identity, admitted.tid)?;
            if thread != *admitted {
                return Err(DiagnosticError::WrongProcess);
            }
        }
        active.accept(
            identity,
            epoch,
            report,
            BootInstant::now().map_err(|_| DiagnosticError::Expired)?,
        )?;
        self.changed.notify_all();
        Ok(())
    }
}

impl Active {
    fn stage(&self) -> DiagnosticStage {
        if self.report.is_some() {
            DiagnosticStage::FrameworkAndPorts
        } else if self.worker.is_some() {
            DiagnosticStage::NativeMeasurement
        } else {
            DiagnosticStage::WorkerStart
        }
    }

    fn next_deadline(
        &self,
        now: BootInstant,
        budget: Duration,
    ) -> Result<BootDeadline, DiagnosticError> {
        let remaining = self
            .run_deadline
            .remaining(now)
            .ok_or(DiagnosticError::Expired)?;
        now.after(remaining.min(budget))
            .map_err(|_| DiagnosticError::Expired)
    }

    fn finish(
        &mut self,
        worker: WorkerIdentity,
        session: u64,
        epoch: u64,
        now: BootInstant,
        authenticate_thread: impl FnOnce(DiagnosticThreadIdentity) -> Result<(), DiagnosticError>,
    ) -> Result<(), DiagnosticError> {
        if self.deadline.expired(now) {
            return Err(DiagnosticError::Expired);
        }
        if self.worker != Some(worker) {
            return Err(DiagnosticError::WrongProcess);
        }
        let task = self.task.as_ref().ok_or(DiagnosticError::StaleSession)?;
        if task.session != session
            || task.core_epoch != epoch
            || self.finished
            || self.report.is_none()
        {
            return Err(DiagnosticError::StaleSession);
        }
        if task.native_collector == NativeCollector::AndroidWorker {
            let native = self.native.as_ref().ok_or(DiagnosticError::StaleSession)?;
            authenticate_thread(*native)?;
        }
        self.finished = true;
        Ok(())
    }
    fn claim(
        &mut self,
        identity: WorkerIdentity,
        now: BootInstant,
    ) -> Result<Option<DiagnosticWorkerTask>, DiagnosticError> {
        if self.deadline.expired(now) {
            return Err(DiagnosticError::Expired);
        }
        // A USAP is forked before this run and specializes only at launch.
        // prepare_fresh has already removed the preceding dedicated worker.
        // Pin the authenticated specialized identity, including start_ticks,
        // and keep that identity stable across every subsequent report.
        if self.worker.is_some_and(|previous| previous != identity) {
            return Err(DiagnosticError::WrongProcess);
        }
        if self
            .task
            .as_ref()
            .and_then(|task| task.routes.as_ref())
            .and_then(|fixture| fixture.rule_uid)
            .is_some_and(|uid| uid != identity.uid)
        {
            return Err(DiagnosticError::WrongProcess);
        }
        if self.task.is_some() && self.worker.is_none() {
            self.deadline = self.next_deadline(now, NATIVE_BUDGET)?;
            self.worker = Some(identity);
        }
        Ok(self.task.clone())
    }
    fn accept(
        &mut self,
        identity: WorkerIdentity,
        epoch: u64,
        report: DiagnosticWorkerReport,
        now: BootInstant,
    ) -> Result<(), DiagnosticError> {
        if self.deadline.expired(now) {
            return Err(DiagnosticError::Expired);
        }
        if self.session != report.session || epoch != report.core_epoch {
            return Err(DiagnosticError::StaleSession);
        }
        if self.worker != Some(identity) {
            return Err(DiagnosticError::WrongProcess);
        }
        if self.report.is_some() {
            return Err(DiagnosticError::StaleSession);
        }
        let task = self.task.as_ref().ok_or(DiagnosticError::StaleSession)?;
        if task.native_collector != report.native.collector() {
            return Err(DiagnosticError::Malformed);
        }
        if let WorkerNativeReport::Measured { native, twin, .. } = &report.native {
            if self.native.is_none() {
                return Err(DiagnosticError::StaleSession);
            }
            if !native.bounded_for_routes(task.routes.as_ref())
                || twin
                    .as_ref()
                    .is_some_and(|sample| !task.read_twin || !sample.bounded_for_routes(None))
            {
                return Err(DiagnosticError::Malformed);
            }
        }
        // Delivery is intentionally separate from worker completion. A later
        // Java failure/death must retain this already accepted measurement.
        self.deadline = self.next_deadline(now, FRAMEWORK_BUDGET)?;
        self.report = Some(report.native);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publisher::Publisher;
    use vpnhide_core_rpc::{CanonicalConfig, NativeBackend, NativeRuntime, StateSnapshot};

    #[test]
    fn automatic_retries_are_bounded_and_preserve_leaks_and_cleanup_holds() {
        assert!(transient_worker_error(&io::ErrorKind::TimedOut.into()));
        assert!(transient_worker_error(&io::ErrorKind::WouldBlock.into()));
        assert!(!transient_worker_error(
            &io::ErrorKind::PermissionDenied.into()
        ));
        assert_eq!(
            retry_delay(1, true, true, true, false),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            retry_delay(2, true, true, true, false),
            Some(Duration::from_secs(10))
        );
        assert_eq!(retry_delay(3, true, true, true, false), None);
        assert_eq!(retry_delay(1, false, true, true, false), None);
        assert_eq!(retry_delay(1, true, false, true, false), None);
        assert_eq!(retry_delay(1, true, true, false, false), None);
        assert_eq!(retry_delay(1, true, true, true, true), None);
        let mut inner = Inner::default();
        assert!(!inner.native_cleanup_can_be_rechecked(Some(false)));
        inner.pending_cleanup.push(task().fixture.unwrap());
        assert!(inner.native_cleanup_can_be_rechecked(Some(false)));
        assert!(!inner.native_cleanup_can_be_rechecked(None));
        inner.unidentified_cleanup = true;
        assert!(!inner.native_cleanup_can_be_rechecked(Some(false)));
    }

    fn task() -> DiagnosticWorkerTask {
        DiagnosticWorkerTask {
            native_collector: NativeCollector::AndroidWorker,
            read_twin: false,
            framework: true,
            routes: None,
            session: 7,
            core_epoch: 9,
            fixture: Some(NativeFixtureSpec {
                session: 7,
                interface: InterfaceId {
                    name: "tun000000000007".into(),
                    index: 15,
                },
                flags: 4240,
                mtu: 1543,
                ordinary: OrdinaryControl {
                    interface: InterfaceId {
                        name: "lo".into(),
                        index: 1,
                    },
                    flags: 73,
                    mtu: 65536,
                },
            }),
        }
    }
    fn identity(ticks: u64) -> WorkerIdentity {
        WorkerIdentity {
            network_namespace: (1, 2),
            process: ProcessIdentity {
                pid: 456,
                start_ticks: ticks,
            },
            uid: 10123,
            zygote: ProcessIdentity {
                pid: 2,
                start_ticks: 20,
            },
        }
    }
    fn report() -> DiagnosticWorkerReport {
        DiagnosticWorkerReport {
            session: 7,
            core_epoch: 9,
            native: WorkerNativeReport::Measured {
                zygisk: Some(ZygiskHeartbeat::Missing),
                native: Box::new(vpnhide_checks::fixture::observe("tun000000000007")),
                twin: None,
            },
        }
    }
    #[test]
    fn core_owned_native_work_accepts_only_an_ack_from_the_claimed_android_worker() {
        let now = BootInstant::at(100);
        let mut core_task = task();
        core_task.native_collector = NativeCollector::CoreWorker;
        let mut active = Active {
            session: 7,
            deadline: now.after(NATIVE_BUDGET).unwrap(),
            run_deadline: now.after(RUN_BUDGET).unwrap(),
            task: Some(core_task),
            worker: Some(identity(30)),
            report: None,
            native: None,
            finished: false,
            framework: None,
            ports: None,
        };
        // App-supplied measurements cannot replace Core's observations.
        assert_eq!(
            active.accept(identity(30), 9, report(), now),
            Err(DiagnosticError::Malformed)
        );
        let ack = DiagnosticWorkerReport {
            session: 7,
            core_epoch: 9,
            native: WorkerNativeReport::CoreOwned,
        };
        assert_eq!(
            active.accept(identity(31), 9, ack.clone(), now),
            Err(DiagnosticError::WrongProcess)
        );
        assert_eq!(
            active.accept(identity(30), 8, ack.clone(), now),
            Err(DiagnosticError::StaleSession)
        );
        active.accept(identity(30), 9, ack.clone(), now).unwrap();
        assert_eq!(active.deadline.expires_millis().unwrap(), 125_000);
        assert!(active.report.as_ref().unwrap().measurement().is_none());
        assert!(active.native.is_none());
        assert_eq!(
            active.accept(identity(30), 9, ack, now),
            Err(DiagnosticError::StaleSession)
        );
        assert_eq!(
            active.finish(identity(31), 7, 9, now, |_| unreachable!()),
            Err(DiagnosticError::WrongProcess)
        );
        active
            .finish(identity(30), 7, 9, now, |_| {
                panic!("Core-owned work must not depend on an Android native collector thread")
            })
            .unwrap();
        // The same ack cannot skip a required Zygisk/Android measurement.
        active.task.as_mut().unwrap().native_collector = NativeCollector::AndroidWorker;
        active.report = None;
        assert_eq!(
            active.accept(
                identity(30),
                9,
                DiagnosticWorkerReport {
                    session: 7,
                    core_epoch: 9,
                    native: WorkerNativeReport::CoreOwned,
                },
                now
            ),
            Err(DiagnosticError::Malformed)
        );
    }
    #[test]
    fn claim_deadline_epoch_pid_reuse_and_report_replay_are_fenced() {
        let now = BootInstant::at(100);
        let mut active = Active {
            session: 7,
            deadline: now.after(START_BUDGET).unwrap(),
            run_deadline: now.after(RUN_BUDGET).unwrap(),
            task: None,
            worker: None,
            report: None,
            native: None,
            finished: false,
            framework: None,
            ports: None,
        };
        // No claim before fresh-process preparation has completed.
        assert_eq!(active.claim(identity(24), now), Ok(None));
        assert_eq!(
            active.accept(identity(24), 9, report(), now),
            Err(DiagnosticError::WrongProcess)
        );
        active.task = Some(task());
        // The specialized USAP was born before the old launch-time threshold.
        // Its actual process identity must remain pinned after this first claim.
        assert_eq!(active.claim(identity(24), now), Ok(Some(task())));
        let native_deadline = active.deadline.expires_millis().unwrap();
        assert_eq!(native_deadline, 110_000);
        assert_eq!(
            active.claim(identity(24), BootInstant::at(109)),
            Ok(Some(task()))
        );
        assert_eq!(active.deadline.expires_millis().unwrap(), native_deadline);
        assert_eq!(
            active.claim(identity(31), now),
            Err(DiagnosticError::WrongProcess)
        );
        let mut old_epoch = report();
        old_epoch.core_epoch = 8;
        assert_eq!(
            active.accept(identity(24), 9, old_epoch, now),
            Err(DiagnosticError::StaleSession)
        );
        assert_eq!(
            active.accept(identity(31), 9, report(), now),
            Err(DiagnosticError::WrongProcess)
        );
        assert_eq!(
            active.accept(identity(24), 9, report(), BootInstant::at(120)),
            Err(DiagnosticError::Expired)
        );
        assert!(active.report.is_none());
        assert_eq!(
            active.accept(identity(24), 9, report(), now),
            Err(DiagnosticError::StaleSession)
        );
        active.native = Some(DiagnosticThreadIdentity {
            uid: 10123,
            pid: 456,
            process_start_ticks: 24,
            tid: 457,
            thread_start_ticks: 31,
        });
        assert_eq!(active.accept(identity(24), 9, report(), now), Ok(()));
        assert_eq!(
            active.accept(identity(24), 9, report(), now),
            Err(DiagnosticError::StaleSession)
        );
    }
    #[test]
    fn accepted_native_observation_survives_later_worker_death_and_cannot_finish_without_revalidation()
     {
        let now = BootInstant::at(100);
        let thread = DiagnosticThreadIdentity {
            uid: 10123,
            pid: 456,
            process_start_ticks: 30,
            tid: 457,
            thread_start_ticks: 31,
        };
        let mut active = Active {
            session: 7,
            deadline: now.after(NATIVE_BUDGET).unwrap(),
            run_deadline: now.after(RUN_BUDGET).unwrap(),
            task: Some(task()),
            worker: Some(identity(30)),
            report: None,
            native: Some(thread),
            finished: false,
            framework: None,
            ports: None,
        };
        assert_eq!(
            active.finish(identity(30), 7, 9, now, |_| Ok(())),
            Err(DiagnosticError::StaleSession)
        );
        let mut observation = report();
        let WorkerNativeReport::Measured { twin, .. } = &mut observation.native else {
            unreachable!()
        };
        *twin = Some(Box::new(vpnhide_checks::fixture::observe(
            "vht000000010007",
        )));
        // Core must request the paired read. It cannot contain an unrelated
        // second set of routes, even on a task with a route fixture.
        assert_eq!(
            active.accept(identity(30), 9, observation.clone(), now),
            Err(DiagnosticError::Malformed)
        );
        active.task.as_mut().unwrap().read_twin = true;
        let mut extra = observation.clone();
        let WorkerNativeReport::Measured {
            twin: Some(sample), ..
        } = &mut extra.native
        else {
            unreachable!()
        };
        sample.routes = Some(RouteMeasurement::unavailable(ProbeError::Timeout));
        assert_eq!(
            active.accept(identity(30), 9, extra, now),
            Err(DiagnosticError::Malformed)
        );
        let expected = observation.native.clone();
        active.accept(identity(30), 9, observation, now).unwrap();
        assert_eq!(active.deadline.expires_millis().unwrap(), 125_000);
        assert!(!active.finished);
        assert_eq!(active.report, Some(expected.clone()));
        // Java collection may still be running or the process may have died.
        assert_eq!(
            active.finish(identity(30), 7, 9, now, |_| Err(
                DiagnosticError::WrongProcess
            )),
            Err(DiagnosticError::WrongProcess)
        );
        assert!(!active.finished);
        assert_eq!(
            active.finish(identity(30), 7, 9, BootInstant::at(125), |_| Ok(())),
            Err(DiagnosticError::Expired)
        );
        assert_eq!(active.report, Some(expected.clone()));
        // The Android process can suspend without CLOCK_MONOTONIC advancing.
        // A later boot-time sample expires every admission while retaining the
        // observation accepted before suspension for cleanup/attribution.
        let resumed = BootInstant::at(300);
        assert_eq!(
            active.claim(identity(30), resumed),
            Err(DiagnosticError::Expired)
        );
        assert_eq!(
            active.accept(identity(30), 9, report(), resumed),
            Err(DiagnosticError::Expired)
        );
        assert_eq!(
            active.finish(identity(30), 7, 9, resumed, |_| panic!(
                "expired authority must not authenticate/finish"
            )),
            Err(DiagnosticError::Expired)
        );
        assert!(!active.finished);
        assert_eq!(active.report, Some(expected));
        active
            .finish(identity(30), 7, 9, now, |actual| {
                assert_eq!(actual, thread);
                Ok(())
            })
            .unwrap();
        assert!(active.finished);
        assert_eq!(
            active.finish(identity(30), 7, 9, now, |_| Ok(())),
            Err(DiagnosticError::StaleSession)
        );
    }
    fn state() -> Arc<CoreState> {
        CoreState::new(Publisher::new(
            9,
            StateSnapshot {
                config: Some(vpnhide_migration_policy::with_self_target(
                    CanonicalConfig::default(),
                    vpnhide_migration_policy::APP_PACKAGE,
                )),
                runtime: vpnhide_core_rpc::Runtime {
                    native: crate::native_status::selected_fixture(NativeBackend::Builtin),
                    ..Default::default()
                },
                ..Default::default()
            },
        ))
    }
    #[test]
    fn known_no_native_boot_admits_a_framework_only_run_without_native_preparation() {
        use vpnhide_core_rpc::{NativeBootOutcome, NativeBootStatus, ZygiskTargets};
        let state = state();
        state.publisher.update(|snapshot| {
            snapshot.runtime.native = NativeRuntime {
                boot: Some(NativeBootStatus {
                    selection_evidence: None,
                    selection_conflict: None,
                    boot_id: "test-boot".into(),
                    decided_epoch: 9,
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
            };
        });
        let coordinator = Arc::new(Coordinator {
            spawn: |_| Ok(()),
            ..Default::default()
        });
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        let run = coordinator.request(state.clone(), true).unwrap();
        assert_eq!(run.plan.context.native, NativeCoverage::Absent);
        assert!(!run.plan.required.iter().any(|check| check.native()));
        // The host cannot launch Android. Failure must be at worker start,
        // rather than opening /dev/net/tun or manufacturing native observations.
        let failure = coordinator.measure(&state, run.session).err().unwrap();
        assert_eq!(failure.failure.stage, DiagnosticStage::WorkerStart);
        assert!(failure.evidence.native.is_none());
        assert_eq!(failure.cleanup_confirmed, Some(true));
    }
    #[test]
    fn installing_the_apk_after_boot_admits_the_first_automatic_run() {
        let state = state();
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let coordinator = Arc::new(Coordinator {
            spawn: |_| Ok(()),
            ..Default::default()
        });
        coordinator.configure(app.clone());
        assert_eq!(
            coordinator.request(state.clone(), false),
            Err(DiagnosticError::Busy)
        );
        assert!(state.snapshot().autonomous_diagnostics.is_none());
        assert_eq!(coordinator.inner.lock().unwrap().attempts, 0);

        fs::create_dir(&app).unwrap();
        let owner = fs::metadata(&app).unwrap().uid();
        for uid in [None, Some(owner + 1)] {
            coordinator.projected_worker(&state.publisher, uid);
            assert_eq!(
                coordinator.request(state.clone(), false),
                Err(DiagnosticError::Busy)
            );
            assert_eq!(
                coordinator.request(state.clone(), true),
                Err(DiagnosticError::Busy)
            );
            assert!(state.snapshot().autonomous_diagnostics.is_none());
            assert_eq!(coordinator.inner.lock().unwrap().attempts, 0);
        }
        coordinator.projected_worker(&state.publisher, Some(owner));
        let run = coordinator.request(state.clone(), false).unwrap();
        assert_eq!(run.session, 1);
        coordinator.projected_worker(&state.publisher, Some(owner));
        assert_eq!(
            coordinator.request(state.clone(), false).unwrap().session,
            run.session
        );
        let stale = || state.snapshot().autonomous_diagnostics.unwrap().stale;
        assert!(!stale());
        coordinator.projected_worker(&state.publisher, None);
        assert!(stale());
    }

    #[test]
    fn unprepared_managed_target_cannot_admit_a_false_clean_run() {
        let state = state();
        state
            .publisher
            .update(|snapshot| snapshot.config = Some(CanonicalConfig::default()));
        let coordinator = Arc::new(Coordinator::default());
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        assert_eq!(coordinator.request(state, true), Err(DiagnosticError::Busy));
        assert!(coordinator.inner.lock().unwrap().active.is_none());
    }
    #[test]
    fn incomplete_identity_retains_only_stale_evidence_and_reads_do_not_restart_work() {
        let state = state();
        let coordinator = Arc::new(Coordinator::default());
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        let snapshot = state.snapshot();
        let last = DiagnosticRun {
            kernel_filters: None,
            android_twin: None,
            zygisk: None,
            android_paths: Default::default(),
            bind_request_denied: false,
            link_request_denial: None,
            ports: None,
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            session: 3,
            framework: None,
            fingerprint: fingerprint(&state, &snapshot),
            plan: plan(&snapshot),
            stale: false,
            outcome: DiagnosticOutcome::Infrastructure {
                failure: DiagnosticFailure {
                    stage: DiagnosticStage::WorkerStart,
                    kind: DiagnosticFailureKind::Unavailable,
                    detail: "unavailable".into(),
                },
                native: None,
                cleanup_confirmed: None,
            },
        };
        assert!(!last.fingerprint.reusable());
        coordinator.inner.lock().unwrap().last = Some(last.clone());
        let retained = coordinator.request(state.clone(), false).unwrap();
        assert_eq!(retained.session, 3);
        assert!(!retained.stale);
        assert!(coordinator.inner.lock().unwrap().active.is_none());
        state.publisher.update(|s| {
            let config = s.config.as_mut().unwrap();
            config.debug = true;
            config.debug_switch = true;
            config
                .apps
                .entry("com.example.reader".into())
                .or_default()
                .java = true;
            s.config_revision += 1;
        });
        assert_eq!(coordinator.request(state.clone(), false).unwrap(), last);
        assert!(coordinator.inner.lock().unwrap().active.is_none());
        // A concurrent mutation/unknown effect prohibits even explicit force.
        state.publisher.update(|s| s.mutation_held = true);
        assert_eq!(coordinator.request(state, true), Err(DiagnosticError::Busy));
    }
    #[test]
    fn publication_invalidates_evidence_atomically_with_policy_and_delivery_changes() {
        let state = state();
        let snapshot = state.snapshot();
        let last = DiagnosticRun {
            kernel_filters: None,
            android_twin: None,
            zygisk: None,
            android_paths: Default::default(),
            bind_request_denied: false,
            link_request_denial: None,
            ports: None,
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            session: 3,
            framework: None,
            fingerprint: fingerprint(&state, &snapshot),
            plan: plan(&snapshot),
            stale: false,
            outcome: DiagnosticOutcome::Running,
        };
        state
            .publisher
            .update(|s| s.autonomous_diagnostics = Some(last));
        assert!(!state.snapshot().autonomous_diagnostics.unwrap().stale);
        state.publisher.update(|s| {
            s.config.as_mut().unwrap().debug = true;
            s.debug_lease = true;
        });
        assert!(!state.snapshot().autonomous_diagnostics.unwrap().stale);
        state.publisher.update(enable_filesystem_checks);
        assert!(state.snapshot().autonomous_diagnostics.unwrap().stale);
        state.publisher.update(|s| {
            let (policy, runtime) = context_digests(s);
            let run = s.autonomous_diagnostics.as_mut().unwrap();
            run.fingerprint.policy_sha256 = policy;
            run.fingerprint.runtime_sha256 = runtime;
            run.stale = false;
        });
        assert!(!state.snapshot().autonomous_diagnostics.unwrap().stale);
        state
            .publisher
            .update(|s| s.runtime.native.invalidate(Default::default()));
        assert!(state.snapshot().autonomous_diagnostics.unwrap().stale);
    }
    #[test]
    fn stale_read_never_claims_an_active_owner_and_only_current_identity_changes_context() {
        let state = state();
        state.publisher.update(|s| {
            s.runtime.native.observation.owner = ObservedOwner::KpmUnavailable;
            s.runtime.native.observation.kpm_observation_error =
                Some("unreadable inventory".into());
        });
        let before = fingerprint(&state, &state.snapshot());
        assert_eq!(state.snapshot().native_view().observed, None);
        state.publisher.update(|s| {
            s.runtime.native.observation.kpm_observation_error = Some("still unreadable".into())
        });
        assert_eq!(fingerprint(&state, &state.snapshot()), before);
        state.publisher.update(|s| {
            s.runtime.native.observation.owner =
                ObservedOwner::Live(vpnhide_core_rpc::NativeRuntimeStatus {
                    backend: NativeBackend::Builtin,
                    kernel_version: 1,
                    installed_hooks: 0x3ff,
                    status_error: 0,
                });
        });
        let current = fingerprint(&state, &state.snapshot());
        assert_ne!(current, before);
        state
            .publisher
            .update(|s| s.runtime.native.observation.owner = ObservedOwner::Absent);
        assert_ne!(fingerprint(&state, &state.snapshot()), current);
    }

    fn enable_filesystem_checks(snapshot: &mut StateSnapshot) {
        snapshot
            .config
            .as_mut()
            .unwrap()
            .settings
            .optional_features
            .insert(vpnhide_activator::OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS.to_owned());
    }

    #[test]
    fn package_visibility_and_ports_do_not_depend_on_user_targets() {
        use vpnhide_core_rpc::AppConfig;
        let plan =
            |snapshot: &_| plan_with_platform(snapshot, FrameworkCoverage::Expected, Some(37));
        let state = state();
        let mut snapshot = state.snapshot();
        snapshot.config = Some(CanonicalConfig::default());
        let base_plan = plan(&snapshot);
        assert!(
            base_plan
                .required
                .contains(&RequiredCheck::PackageVisibility)
        );
        assert!(base_plan.required.contains(&RequiredCheck::Ports));
        let base_policy = policy_digest(&snapshot);
        let user_target = "com.example.observer";
        snapshot.config.as_mut().unwrap().apps.insert(
            user_target.into(),
            AppConfig {
                app_hiding: true,
                ports: true,
                ..Default::default()
            },
        );
        assert_eq!(plan(&snapshot), base_plan);
        assert_eq!(policy_digest(&snapshot), base_policy);
        snapshot.config.as_mut().unwrap().apps.remove(user_target);
        assert_eq!(plan(&snapshot), base_plan);
        assert_eq!(policy_digest(&snapshot), base_policy);

        let fixture = vpnhide_diagnostic_model::framework_packages::PACKAGE_VISIBILITY_TARGET;
        let mut fixture_app = AppConfig {
            java: true,
            app_hiding: true,
            ports: true,
            hidden: true,
            ..Default::default()
        };
        fixture_app.native.enabled = true;
        let config = snapshot.config.as_mut().unwrap();
        config.apps.insert(fixture.into(), fixture_app);
        config.settings.auto_hidden_packages.insert(fixture.into());
        config
            .settings
            .auto_hidden_packages
            .insert("com.example.vpn".into());
        config.settings.auto_hide_vpn_services = false;
        config.settings.auto_hide_vpn_name = true;
        config
            .settings
            .auto_hide_excluded_packages
            .insert(fixture.into());
        assert_eq!(plan(&snapshot), base_plan);
        assert_eq!(policy_digest(&snapshot), base_policy);
        enable_filesystem_checks(&mut snapshot);
        assert_ne!(plan(&snapshot), base_plan);
        assert_ne!(policy_digest(&snapshot), base_policy);
    }

    #[test]
    fn new_successful_receipts_preserve_context_but_failed_delivery_does_not() {
        use vpnhide_core_rpc::{ApplyError, ApplyState};
        let mut snapshot = state().snapshot();
        let before = context_digests(&snapshot);
        snapshot.runtime.ports.last_attempt = Some(vpnhide_core_rpc::PortsAttempt {
            source: vpnhide_core_rpc::PortsSource::BootRetry,
            target_count: 2,
            netd_ready: None,
            detail: "same policy".into(),
            at_ms: 99,
        });
        assert_eq!(context_digests(&snapshot), before);
        snapshot.runtime.ports.ipv6 = ApplyState::Failed(ApplyError::FirewallRejected);
        assert_ne!(context_digests(&snapshot), before);
        snapshot.runtime.ports = Default::default();
        snapshot.runtime.native.receiver_mut().unwrap().policy = ApplyState::Applying;
        assert_eq!(context_digests(&snapshot), before);
        snapshot.runtime.native.receiver_mut().unwrap().policy = ApplyState::Applied(
            crate::runtime::native_id(vpnhide_core_rpc::NativeBackend::Builtin, "wire", None),
        );
        assert_eq!(context_digests(&snapshot), before);
        snapshot.runtime.native.receiver_mut().unwrap().policy =
            ApplyState::Failed(ApplyError::NativeRejected);
        assert_ne!(context_digests(&snapshot), before);
    }

    #[test]
    fn kpm_observation_failure_keeps_builtin_context_but_conflict_blocks_admission() {
        let state = state();
        state.publisher.update(|s| {
            s.runtime.native.observation.owner =
                ObservedOwner::Live(vpnhide_core_rpc::NativeRuntimeStatus {
                    backend: NativeBackend::Builtin,
                    kernel_version: 1,
                    installed_hooks: 0x3ff,
                    status_error: 0,
                });
        });
        let before = fingerprint(&state, &state.snapshot());
        state.publisher.update(|s| {
            s.runtime.native.observation.kpm_observation_error =
                Some("unrecognized KPM inventory ABI".into());
        });
        let snapshot = state.snapshot();
        assert_eq!(fingerprint(&state, &snapshot), before);
        let coordinator = Arc::new(Coordinator {
            spawn: |_| Ok(()),
            ..Default::default()
        });
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        let mut run = coordinator.request(state.clone(), true).unwrap();
        state
            .publisher
            .update(|s| crate::backend::mark_runtime_conflict(&mut s.runtime.native.observation));
        assert_ne!(fingerprint(&state, &state.snapshot()), before);
        assert_eq!(
            coordinator.request(state.clone(), true),
            Err(DiagnosticError::Busy)
        );

        state
            .publisher
            .update(|s| s.runtime.native = snapshot.runtime.native);
        assert_eq!(fingerprint(&state, &state.snapshot()), before);
        run.outcome = DiagnosticOutcome::Infrastructure {
            failure: DiagnosticFailure {
                stage: DiagnosticStage::NativeFixture,
                kind: DiagnosticFailureKind::Unavailable,
                detail: "fixture finished".into(),
            },
            native: None,
            cleanup_confirmed: Some(true),
        };
        let run = publish_completion(&state, run);
        assert!(run.stale);
        let session = run.session;
        let mut inner = coordinator.inner.lock().unwrap();
        inner.active = None;
        inner.last = Some(run);
        drop(inner);
        assert_eq!(
            coordinator.request(state, false).unwrap().session,
            session + 1
        );
    }
    #[test]
    fn assessment_is_core_owned_and_changes_atomically_with_its_source_run() {
        use vpnhide_diagnostic_model::ReuseBlocker;
        let state = state();
        let snapshot = state.snapshot();
        let run = DiagnosticRun {
            kernel_filters: None,
            android_twin: None,
            zygisk: None,
            android_paths: Default::default(),
            bind_request_denied: false,
            link_request_denial: None,
            ports: None,
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            session: 9,
            fingerprint: fingerprint(&state, &snapshot),
            plan: plan(&snapshot),
            outcome: DiagnosticOutcome::Running,
            framework: None,
            stale: false,
        };
        state
            .publisher
            .update(|s| s.autonomous_diagnostics = Some(run.clone()));
        let published = state.snapshot();
        assert_eq!(published.autonomous_assessment, Some(run.assessment()));
        assert!(
            !published
                .autonomous_assessment
                .unwrap()
                .reuse_blockers
                .contains(&ReuseBlocker::ConditionsChanged)
        );
        state.publisher.update(|s| {
            s.config
                .as_mut()
                .unwrap()
                .apps
                .remove(vpnhide_migration_policy::APP_PACKAGE);
        });
        let published = state.snapshot();
        assert!(published.autonomous_diagnostics.as_ref().unwrap().stale);
        assert_eq!(
            published.autonomous_assessment,
            Some(
                published
                    .autonomous_diagnostics
                    .as_ref()
                    .unwrap()
                    .assessment()
            )
        );
        state.publisher.update(|s| s.autonomous_diagnostics = None);
        assert!(state.snapshot().autonomous_assessment.is_none());
    }

    #[test]
    fn cached_worker_parent_rejects_exit_and_pid_reuse() {
        let root = tempfile::tempdir().unwrap();
        let mut inner = Inner::default();
        assert!(!inner.zygote_changed(root.path()));
        let dir = root.path().join("123");
        fs::create_dir(&dir).unwrap();
        let stat = |ticks| format!("123 (zygote64) S {}{ticks}", "0 ".repeat(18));
        fs::write(dir.join("stat"), stat(10)).unwrap();
        inner.last_zygote = Some(process::process_identity(root.path(), 123).unwrap());
        assert!(!inner.zygote_changed(root.path()));
        fs::write(dir.join("stat"), stat(11)).unwrap();
        assert!(inner.zygote_changed(root.path()));
        fs::remove_file(dir.join("stat")).unwrap();
        assert!(inner.zygote_changed(root.path()));
    }

    #[test]
    fn policy_readback_timestamp_does_not_restart_the_heavy_suite() {
        let state = state();
        let snapshot = state.snapshot();
        let before = context_digests(&snapshot);
        state.publisher.update(|s| {
            s.runtime.native.zygisk_lifecycle = Some(vpnhide_core_rpc::ZygiskLifecycle::pending(
                vpnhide_core_rpc::ZygiskAuthorizationRef {
                    operation: 8,
                    boot_id: "boot".into(),
                    generation: 8,
                    policy_sha256: "a".repeat(64),
                    directory_device: 1,
                    directory_inode: 2,
                },
                7,
            ))
        });
        state.publisher.update(|s| {
            s.runtime
                .native
                .zygisk_lifecycle
                .as_mut()
                .unwrap()
                .observed_at_boot_ms = Some(400);
        });
        assert_eq!(context_digests(&state.snapshot()), before);
    }
    #[test]
    fn uncertain_cleanup_holds_force_and_changed_context_admission() {
        let state = state();
        let coordinator = Arc::new(Coordinator::default());
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        coordinator.inner.lock().unwrap().unidentified_cleanup = true;
        assert_eq!(
            coordinator.request(state.clone(), true),
            Err(DiagnosticError::Busy)
        );
        state.publisher.update(enable_filesystem_checks);
        assert_eq!(
            coordinator.request(state, false),
            Err(DiagnosticError::Busy)
        );
        assert!(coordinator.inner.lock().unwrap().active.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated network namespace with lo up and /dev/net/tun"]
    fn transient_retry_waits_for_identified_cleanup_without_spending_the_next_attempt() {
        assert_ne!(
            fs::read_link("/proc/self/ns/net").unwrap(),
            PathBuf::from(std::env::var_os("VPNHIDE_HOST_NETNS").unwrap())
        );
        let coordinator = Arc::new(Coordinator {
            spawn: |_| Ok(()),
            ..Default::default()
        });
        let state = state();
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        let first = coordinator.request(state.clone(), false).unwrap();
        let fixture = TunFixture::create(first.session).unwrap();
        coordinator.queue_native_cleanup(&fixture.spec);
        {
            let mut inner = coordinator.inner.lock().unwrap();
            inner.active = None;
            let tracked = inner.native_cleanup_can_be_rechecked(Some(false));
            let delay = retry_delay(inner.attempts, true, tracked, true, false).unwrap();
            assert_eq!(delay, Duration::from_secs(5));
            inner.retry_at = BootDeadline::from_now(Duration::ZERO).ok();
        }
        assert_eq!(
            coordinator.request(state.clone(), false),
            Err(DiagnosticError::Busy)
        );
        assert_eq!(coordinator.inner.lock().unwrap().attempts, 1);
        drop(fixture);
        assert_eq!(
            coordinator.request(state, false).unwrap().session,
            first.session + 1
        );
        let inner = coordinator.inner.lock().unwrap();
        assert_eq!(inner.attempts, 2);
        assert!(inner.pending_cleanup.is_empty());
    }

    #[test]
    fn thread_creation_failure_settles_the_published_attempt() {
        let state = state();
        let coordinator = Arc::new(Coordinator {
            spawn: |_| Err(std::io::Error::other("injected thread exhaustion")),
            ..Default::default()
        });
        let app_dir = tempfile::tempdir().unwrap();
        coordinator.configure(app_dir.path().to_owned());
        assert_eq!(
            coordinator.request(state.clone(), true),
            Err(DiagnosticError::Disabled)
        );
        let published = state
            .snapshot()
            .autonomous_diagnostics
            .expect("attempt published");
        assert!(matches!(
            published.outcome,
            DiagnosticOutcome::Infrastructure {
                native: None,
                cleanup_confirmed: None,
                ..
            }
        ));
        assert!(coordinator.inner.lock().unwrap().active.is_none());
    }
    #[test]
    fn root_or_ordinary_app_process_cannot_join_the_dedicated_worker_session() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            worker_identity(
                Path::new("/proc"),
                directory.path(),
                PeerCred {
                    uid: 0,
                    gid: 0,
                    pid: std::process::id()
                }
            ),
            Err(DiagnosticError::WrongProcess)
        );
        assert_eq!(
            worker_identity(
                Path::new("/proc"),
                directory.path(),
                PeerCred {
                    uid: 10123,
                    gid: 10123,
                    pid: std::process::id()
                }
            ),
            Err(DiagnosticError::WrongProcess)
        );
    }
    #[test]
    fn native_worker_must_share_fixture_network_namespace_and_unknown_is_not_equal() {
        let root = tempfile::tempdir().unwrap();
        for dir in ["self/ns", "123/ns"] {
            fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        assert!(shared_network_namespace(root.path(), 123).is_err());
        fs::write(root.path().join("self/ns/net"), "namespace-a").unwrap();
        fs::write(root.path().join("123/ns/net"), "namespace-b").unwrap();
        assert!(shared_network_namespace(root.path(), 123).is_err());
        fs::remove_file(root.path().join("123/ns/net")).unwrap();
        fs::hard_link(
            root.path().join("self/ns/net"),
            root.path().join("123/ns/net"),
        )
        .unwrap();
        assert!(shared_network_namespace(root.path(), 123).is_ok());
    }
}
