//! The typed RPC wire between the app and the persistent root core.
//! Ownership and lifecycle are documented in `docs/core-architecture.md`.
//!
//! This is a **different boundary** from the frozen kernel control/telemetry protocol
//! (the `protocol` crate / docs/protocol.md); changing core IPC does not touch that.
//!
//! Shape and conventions are lifted from the on-device-proven tarpc-over-UDS setup in
//! floppa-vpn (`floppa-vpn-core/src/rpc.rs`), with one deliberate addition — a version
//! handshake (see [`hello`](VpnhideCore::hello)).
//!
//! # Codec: JSON, deliberately (not bincode)
//!
//! The transport is `tokio_serde::formats::Json`. bincode is not self-describing, so any
//! serde shape that needs the format to describe itself — internally/adjacently tagged
//! enums (`#[serde(tag = …)]`), `#[serde(flatten)]`, `#[serde(untagged)]`,
//! `deserialize_with`, `deserialize_any` — *encodes* fine and *fails to decode* inside
//! the framed transport, surfacing as "connection shut down" rather than a catchable
//! decode error. This wire carries the domain's own internally-tagged vocabulary
//! (config edits, operation outcomes, observation state), so JSON is required. JSON's one
//! hazard: `serde_json` writes a non-finite `f64` as `null` and refuses to read it back —
//! keep every float on the wire finite.
//!
//! # Rule: every wire type round-trips through the wire's codec
//!
//! Every argument and return of every [`VpnhideCore`] method round-trips through
//! `serde_json` in `tests::wire_coverage`. Adding a method or field means adding it there.
//!
//! # Versioning (the divergence from floppa-vpn)
//!
//! floppa-vpn needs no versioning: its helper and UI ship in one APK, always the same
//! build, and installing force-stops every process — two builds cannot be live at once.
//! vpnhide is different: the core is a root-manager module and the app is an APK, updated
//! on **separate channels**, so the two ends can be different builds. [`PROTOCOL_VERSION`]
//! is a single monotonic number, and [`VpnhideCore::hello`] must be the first call: on a
//! mismatch the client refuses and tells the user to update the lagging component, rather
//! than talking a format the peer does not share.

use std::time::Duration;

pub mod attachment_policy;
pub mod automatic_apps;
pub use automatic_apps::{AutomaticRole, ExistingApps, RussianAppRule};
mod backend_choice;
pub use backend_choice::*;
pub mod selection_evidence;
pub use selection_evidence::*;
pub mod canonical;
mod config;
pub mod config_edit;
pub mod config_selection;
mod diag;
mod edit;
mod logcat;
mod maintenance;
pub mod probe_frames;
pub use maintenance::*;
mod runtime;
pub use runtime::*;
mod save;
pub use save::*;
mod native_status;
pub mod port_policy;
pub use native_status::*;
mod native_lifecycle;
pub use native_lifecycle::*;

pub use config::{
    AppConfig, CanonicalConfig, NativeRole, PortPolicy, PortProtocol, PortRule, Settings,
};
pub use diag::{
    DiagnosticProbe, DiagnosticsReport, DiagnosticsRequest, EffectError, ProbeOutput, RootEffect,
};
pub use edit::{ConfigAppField, ConfigEdit, ConfigSetField, ConfigToggle, MAX_BATCH_EDITS};
pub use logcat::{
    LogcatAutoStopReason, LogcatDebugLease, LogcatDebugRestore, LogcatRecordingError,
    LogcatSessionId, LogcatSessionState, LogcatSessionStatus,
};

pub mod recovery;
pub use vpnhide_diagnostic_model::{
    DiagnosticError, DiagnosticRun, DiagnosticWorkerReport, DiagnosticWorkerTask,
    NativeWorkerRequest, PortsFixtureSpec, PortsWorkerRequest,
};

pub use vpnhide_diagnostic_model::framework::{FrameworkWorkerRequest, FrameworkWorkerTask};

/// Monotonic IPC protocol version. Bump on any change to the method set or wire types.
/// The client checks it in [`VpnhideCore::hello`] before any other call.
pub const PROTOCOL_VERSION: u32 = vpnhide_build_contract::RPC_VERSION;

/// Filesystem path of the core's UDS socket. A path socket (never abstract): its
/// SELinux label + owner are what gate access. Kept in sync with the app-side constant.
pub const SOCKET_NAME: &str = "vpnhide-core.sock";

/// Max length-delimited frame on the tarpc transport (bytes). Oversized frames are dropped.
pub const MAX_FRAME_BYTES: usize = 1 << 20; // 1 MiB

/// Soft cap on concurrent accepted client connections (slow consumers / DoS bound).
pub const MAX_CONCURRENT_CONNECTIONS: usize = 8;

/// How long the core holds a [`state_since`](VpnhideCore::state_since) call open waiting
/// for something newer. A long poll mapped onto request/response, not a subscription.
pub const STATE_HOLD: Duration = Duration::from_secs(20);

/// The client's per-call deadline for the state long poll. **Must exceed [`STATE_HOLD`]**:
/// tarpc's default deadline is 10 s, and a call held longer than the caller waits fails on
/// a healthy connection. Every client call sets an explicit deadline in its `Context`.
pub const STATE_POLL_DEADLINE: Duration = Duration::from_secs(30);

/// The client's per-call deadline for ordinary request/response calls.
pub const CALL_DEADLINE: Duration = Duration::from_secs(15);

/// Client deadline for [`VpnhideCore::collect_diagnostics`]: the slowest probe (kernel
/// images) is bounded by core at [`PROBE_MAX_RUNTIME`]; this leaves room on top.
pub const DIAGNOSTICS_DEADLINE: Duration = Duration::from_secs(210);

/// Client deadline for [`VpnhideCore::stop_logcat_recording`]: core waits a few seconds
/// for the child to exit, then copies up to its byte cap into the export dir.
pub const LOGCAT_STOP_DEADLINE: Duration = Duration::from_secs(60);

/// Core's own cap on any single probe's runtime.
pub const PROBE_MAX_RUNTIME: Duration = Duration::from_secs(180);
/// One fixed root snapshot's execution cap, also bounding pending snapshot
/// admission behind the currently running read. This does not apply to exports.
pub const ROOT_SNAPSHOT_MAX_RUNTIME: Duration = Duration::from_secs(35);

/// A durable monotonic identity allocated by core before command submission.
/// Receipts deduplicate exact non-secret requests while retained; expired identities
/// can never dispatch again. Secret-bearing commands are recovered by receipt query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct OperationId(pub u64);

/// Removing VPN Hide is distinct from resetting its policy. A successful
/// request still needs a user-controlled reboot and Android APK removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemovalResult {
    PendingReboot,
    Busy,
    Changed,
    PendingUpdate,
    LegacyModules,
    UnverifiedInstall,
    CleanupFailed,
    NotScheduled,
    Incomplete,
}

/// Only commands requiring dedicated recovery enter the durable command lane.
/// Secret values exist only in the submitted request and the command worker's memory.
/// A submitted SetSuperkey is recovered with get_operation; resubmission refuses
/// IdReused because durable storage intentionally has no secret payload verifier.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoreCommand {
    AcknowledgeBackendOffer {
        base: BaseRef,
        source_commit: String,
        keep: bool,
    },
    StageBackendChoice {
        base: BaseRef,
        request: BackendPreferenceRequest,
    },
    StageCoreReplacement {
        base: BaseRef,
        request: CoreReplacementRequest,
    },
    /// Explicit recovery of a held effect, startup attempt or grant. Ordinary
    /// reapplication goes through reconcile_policy without an operation ID.
    RecoverActivation {
        base: BaseRef,
    },
    SetSuperkey {
        base: BaseRef,
        remember: bool,
        superkey: String,
    },
    ClearSuperkey {
        base: BaseRef,
    },
    Import {
        base: BaseRef,
        config: CanonicalConfig,
        cleanup_legacy: bool,
    },
    MigrateLegacy {
        base: BaseRef,
        mode: LegacyImportMode,
    },
    CleanupLegacy,
    /// Import legacy settings during managed-target preparation. Core reads
    /// and preserves the sources. A fresh setup uses reconcile_policy.
    ImportLegacyTargets {
        base: BaseRef,
    },
    FullReset,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LegacyImportMode {
    Merge,
    Replace,
    Bootstrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DebugLeaseId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DebugLeaseOwner {
    Forensic,
    Logcat,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DebugLease {
    pub id: DebugLeaseId,
    pub owner: DebugLeaseOwner,
    pub expires_at_ms: u64,
}

/// The client's identity in the handshake.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClientHello {
    pub protocol: u32,
    /// The app build, for diagnostics only — never a compatibility input.
    pub build: String,
}

/// The core's answer to [`VpnhideCore::hello`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Handshake {
    /// Compatible: the current core instance/epoch the caller should follow.
    Compatible {
        core_protocol: u32,
        core_build: String,
        epoch: u64,
    },
    /// Incompatible skew: which side is behind. The app surfaces "update the lagging
    /// component"; it does not attempt to speak the other version.
    Incompatible { core_protocol: u32 },
}

/// A published state and which run of the core published it.
///
/// `epoch` identifies the core instance; `revision` only ever grows *within one epoch*.
/// A restart is a new `epoch`, whose `revision` starts over — so the client adopts on an
/// epoch change rather than comparing revisions across runs (this is floppa-vpn's
/// `Published { boot, state }`, renamed to our vocabulary).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Published {
    pub epoch: u64,
    pub revision: u64,
    pub snapshot: StateSnapshot,
}

/// Core-owned facts mirrored into the app: confirmed canonical config, command
/// receipts and root observations. `config: None` means no usable config, distinct
/// from an empty config. App-context measurements remain in the actual app process
/// and are joined with these facts at its observation boundary.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct StateSnapshot {
    #[serde(default)]
    pub runtime: Runtime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_choice: Option<BackendChoiceStatus>,
    #[serde(default)]
    pub maintenance: Option<CoreMaintenanceStatus>,
    #[serde(default)]
    pub maintenance_guard: recovery::MaintenanceGuard,
    #[serde(default)]
    pub autonomous_diagnostics: Option<DiagnosticRun>,
    #[serde(default)]
    pub autonomous_assessment: Option<vpnhide_diagnostic_model::DiagnosticAssessment>,
    #[serde(default)]
    pub startup_error: Option<String>,
    /// Runtime journal failure: terminal receipt may be unavailable until restart.
    #[serde(default)]
    pub storage_fault: Option<String>,
    /// The confirmed canonical config, or `None` when the core has none.
    pub config: Option<CanonicalConfig>,
    /// A monotonic counter that bumps only when the config changes — the base a
    /// [`submit_command`](VpnhideCore::submit_command) conflict-checks against. Distinct from
    /// [`Published::revision`], which bumps on any snapshot change (including observations),
    /// so an observation update never spuriously conflicts a config edit.
    pub config_revision: u64,
    /// Ids of operations still in flight, so the app can show pending intent.
    pub operations_in_flight: Vec<OperationId>,
    /// Admission is held by an unresolved effect, including durable uncertainty after restart.
    #[serde(default)]
    pub mutation_held: bool,
    /// Any active capture lease holds effective debug logging on. User debug intent
    /// remains separate and is restored when the last bounded lease ends.
    #[serde(default)]
    pub debug_lease: bool,
    #[serde(default)]
    pub debug_leases: Vec<DebugLease>,
    /// Bounded recent receipts, including in-flight phase progress.
    #[serde(default)]
    pub operations: Vec<OperationRecord>,
    #[serde(default)]
    pub held_resources: Vec<ConfigPhase>,
}

/// Whether observation evidence is current, never obtained, or explicitly Unknown.
/// Last-good display data may still be present when [`ObservationFreshness::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationFreshness {
    /// No successful observation yet.
    #[default]
    Never,
    /// Authoritative observation is current.
    Current,
    /// Stale or unavailable evidence; do **not** present last-good as current.
    Unknown,
}

/// A native backend family. The natives are mutually exclusive — at most one is `active` at a
/// time — so this doubles as "which family to project the control wire for".
pub use vpnhide_native_policy::NativeHookFamily as NativeBackend;

/// Independent inventory and telemetry. A boot selection and a completed
/// delivery can never manufacture an observation.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct NativeObservation {
    pub owner: ObservedOwner,
    /// KPM can be unreadable while a current kernel owner is fully observable.
    pub kpm_observation_error: Option<String>,
    /// A native inventory saw the runtime and no loaded VPN Hide module.
    /// No supported KPM management channel was found. Older peers omit this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kpm_inventory_only: bool,
    pub installed: Vec<NativeBackend>,
}

/// One observation must not simultaneously claim absence, a live identity
/// and a conflicting status from another backend.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ObservedOwner {
    #[default]
    Never,
    Absent,
    Live(NativeRuntimeStatus),
    KpmWithoutTelemetry,
    KernelUnavailable(String),
    KpmUnavailable,
    Conflict,
}

/// How a selected native backend came to be running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SelectionMode {
    /// Already live when core scanned: the built-in kernel, a backend core loaded
    /// earlier this boot, a KPM that APatch autoloaded or the user loaded by hand
    /// (a supported install method), or the Zygisk module that Zygisk itself injects.
    Adopted,
    /// Core loaded it during this boot's scan.
    Loaded,
    /// Core selected the bundled Zygisk recipient. Publication and the
    /// Android worker's measured coverage are separate observations.
    Authorized,
}

/// One selected package's share of an over-capacity native target set (v7).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeCapacityPackage {
    pub package: String,
    /// The app uids (every profile and clone) the package adds to the target set.
    pub uids: Vec<u32>,
}

/// Why a native target set was refused (v7): it projects to `total` distinct uids and
/// the backends hold `capacity`. `packages` lists every native-selected package with
/// the uids it contributes, most uids first, so the user can choose what to deselect;
/// at least `total - capacity` uids must go. Core never truncates.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeCapacityReport {
    pub total: u32,
    pub capacity: u32,
    pub packages: Vec<NativeCapacityPackage>,
}

/// The once-per-boot native decision (v6). Exactly one backend may run; more than one
/// candidate is a [`NativeBootOutcome::Conflict`] and nothing is loaded or configured.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NativeBootOutcome {
    /// The single candidate is running and receives config.
    Selected {
        backend: NativeBackend,
        mode: SelectionMode,
        /// The load-time filesystem-hiding choice, when core knows it: it loaded the
        /// backend this boot, or read an adopted KPM's load args back from KernelPatch.
        /// `None` for an adopted backend whose load args are unknown.
        filesystem_hiding: Option<bool>,
    },
    /// More than one candidate: nothing was loaded and no config was delivered.
    Conflict {
        installed: Vec<NativeBackend>,
        live: Vec<NativeBackend>,
        staged: Vec<NativeBackend>,
    },
    /// The KPM is the candidate but KernelPatch refused authentication (superkey).
    AwaitingAuthentication { detail: String },
    /// KernelPatch cannot be queried and a VPN Hide KPM may be live, so no other
    /// backend can be loaded safely.
    KpmUnverifiable { detail: String },
    /// A VPN Hide KPM is live (loaded by core earlier, by APatch autoload or by hand)
    /// and is the only candidate, but core cannot drive it: its version is older than
    /// `minimum` or unrecognised, or it failed the status handshake. Nothing is
    /// configured and no second copy is loaded (v7).
    KpmIncompatible {
        /// The version KernelPatch reported, when it reported one.
        found: Option<String>,
        minimum: String,
        detail: String,
    },
    /// The selected backend does not support the running kernel.
    UnsupportedKernel {
        backend: NativeBackend,
        uname: String,
        detail: String,
    },
    /// The selected module is installed but its artifact is missing.
    MissingArtifact {
        backend: NativeBackend,
        path: String,
    },
    /// Loading the selected backend failed.
    LoadFailed {
        backend: NativeBackend,
        /// Loader exit code (`insmod`): 124 timeout, 126 spawn failure, 127 missing,
        /// -1 refused before dispatch. `None` when the loader has no exit code (KPM).
        exit: Option<i32>,
        stderr: String,
        /// At most [`MAX_DMESG_TAIL`] matching kernel log lines.
        dmesg_tail: Vec<String>,
        kprobes: Option<bool>,
        kretprobes: Option<bool>,
        signature_rejected: bool,
    },
    /// The kernel control node belongs to an unknown backend id.
    ForeignOwner { id: u32 },
    /// No native backend is installed or live.
    NoBackend,
    /// Core could not establish the facts it needs (unreadable control node, ...).
    Unknown { detail: String },
}

/// Most kernel-log lines a [`NativeBootOutcome::LoadFailed`] carries.
pub const MAX_DMESG_TAIL: usize = 40;

/// What happened to the Zygisk module's `targets.txt` this boot.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ZygiskTargets {
    /// No Zygisk module directory.
    NotInstalled,
    /// Zygisk is selected; config not delivered yet.
    Pending,
    /// Zygisk is selected and its targets were published.
    Published,
    /// Zygisk is not the selected backend: an empty snapshot replaced its targets.
    Retired,
    /// Retiring failed; Zygisk may still hook previously published targets.
    RetireFailed { detail: String },
}

/// Kernel facts recorded when core loads (or tries to load) the kmod.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct KmodBootReport {
    /// `CONFIG_KPROBES` / `CONFIG_KRETPROBES` from `/proc/config.gz`; `None` = unreadable.
    pub kprobes: Option<bool>,
    pub kretprobes: Option<bool>,
    pub gki_variant: String,
    pub version: String,
    pub uname: String,
}

/// Where a Ports apply came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PortsSource {
    /// The first boot pass after netd's baseline chains exist.
    Boot,
    /// The T+30 s boot safety pass.
    BootRetry,
    /// A config edit or activation repair.
    Edit,
}

/// The typed per-boot native status core publishes (v6).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeBootStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_evidence: Option<NativeSelectionEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_conflict: Option<NativeSelectionEvidence>,
    /// `/proc/sys/kernel/random/boot_id` the decision belongs to.
    pub boot_id: String,
    /// The core epoch that made the decision (a restart in the same boot keeps it).
    pub decided_epoch: u64,
    pub decided_at_ms: u64,
    pub updated_at_ms: u64,
    pub outcome: NativeBootOutcome,
    /// Installed native modules (module.prop, not disabled, not scheduled for removal).
    pub installed: Vec<NativeBackend>,
    /// Live runtime identities at the scan (built-in kernel, a live kmod or KPM).
    pub live: Vec<NativeBackend>,
    /// Modules staged only in `modules_update`: candidates after the next reboot.
    pub staged: Vec<NativeBackend>,
    #[serde(default)]
    pub kmod: Option<KmodBootReport>,
    pub zygisk_targets: ZygiskTargets,
    /// Installed 1.x modules that 2.0 replaced (`vpnhide_ports`, `vpnhide_builtin`).
    /// Their own boot scripts still run beside core, so they are reported even
    /// when the app is never opened (v7).
    #[serde(default)]
    pub obsolete_modules: Vec<String>,
}

/// The base a submitted edit is checked against, for conflict detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BaseRef {
    pub revision: u64,
}

/// The core accepted a durable mutation. It now owns the operation independently of the
/// caller's connection: client death does not cancel it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Accepted {
    pub op: OperationId,
}

/// Why the core refused an edit at submission.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SubmitError {
    /// A stale change to a field another accepted change already moved.
    Conflict { field: String },
    /// The same id was reused with a different payload.
    IdReused,
    /// The bounded receipt window has passed this core-issued identifier.
    Expired,
    /// The bounded command queue has no capacity. No command was admitted.
    Busy,
    /// The core has no usable canonical config and the edit is not a bootstrap/reset.
    Unavailable,
    /// The edit failed validation before any phase could be dispatched.
    Rejected { reason: String },
    /// The edited config projects to more native target uids than the running backend
    /// holds. Nothing was persisted or applied; the previous config stays in effect (v7).
    NativeCapacityExceeded(NativeCapacityReport),
}

/// The phases an operation runs, in the order the config coordinator dispatches them
/// (mirrors `ConfigPhase`): persist the config, run coupled secret/cleanup commands, then
/// activate the native backend and ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ConfigPhase {
    Persist,
    Secret,
    Cleanup,
    Native,
    Ports,
    Maintenance,
}

/// One phase of an operation as the core executed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhaseRecord {
    pub phase: ConfigPhase,
    pub outcome: PhaseOutcome,
}

/// A phase's outcome (mirrors `PhaseOutcome`): known success, known failure and unknown are
/// preserved as distinct, as are not-yet-attempted and still-running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PhaseOutcome {
    NotAttempted,
    Running,
    Confirmed,
    FailedKnown,
    Unknown,
}

/// Per-address-family Ports apply outcome on the wire. IPv4 and IPv6 are not one
/// atomic transaction — callers must read both fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FamilyApplyOutcome {
    Confirmed,
    FailedKnown,
    Unknown,
    NotAttempted,
}

/// Honest Ports dual-family report attached to an operation when a Ports phase ran.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortsFamilyReport {
    pub ipv4: FamilyApplyOutcome,
    pub ipv6: FamilyApplyOutcome,
    pub target_count: u32,
}

/// An operation's durable record: its phases and, once settled, its outcome.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OperationRecord {
    pub op: OperationId,
    pub phases: Vec<PhaseRecord>,
    /// `None` while still running; `Some` once the operation settled.
    pub settled: Option<PhaseOutcome>,
    /// Present when a Ports phase was attempted; carries per-family detail so a
    /// single `PhaseOutcome` cannot pretend IPv4+IPv6 were atomic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<PortsFamilyReport>,
}

/// The app <-> core boundary, spelled for a socket. Intent flows one way, published state
/// the other; nothing here carries in-process handles.
#[tarpc::service]
pub trait VpnhideCore {
    /// Version handshake. **Must be the first call** on a connection. On
    /// [`Handshake::Incompatible`] the client refuses and asks the user to update the
    /// lagging component; it never falls back to a foreign wire format.
    async fn hello(client: ClientHello) -> Handshake;

    /// The first published state newer than what the caller holds (a `watch` over
    /// request/response). `epoch`/`revision` are what the caller last saw. An `epoch`
    /// that is not the core's current run is answered immediately — everything the caller
    /// knew came from a run that is over. Otherwise returns as soon as something strictly
    /// newer exists, and holds the call open up to [`STATE_HOLD`] before returning the
    /// current state unchanged. Nothing is missed and nothing is replayed.
    async fn state_since(epoch: u64, revision: u64) -> Published;

    /// Commit ordinary field intent once and return the settlement directly.
    async fn save(request: SaveRequest) -> Result<SaveResult, SaveError>;
    /// Reapply current policy or prepare the managed target. This never
    /// retries or starts an unresolved maintenance operation.
    async fn reconcile_policy(request: ReconcileRequest) -> Result<ReconcileOutcome, SaveError>;
    /// Explicit user request. No caller-supplied file, module or command.
    async fn remove_vpn_hide(epoch: u64, base: BaseRef) -> RemovalResult;
    /// After transport loss, wait behind admitted work and read current state.
    async fn writer_barrier() -> Result<(), SubmitError>;

    /// Allocate a durable monotonic identity before submission. Abandoned identities may
    /// expire when the bounded receipt window advances; they are never admitted again.
    async fn allocate_operation_id() -> Result<OperationId, SubmitError>;

    async fn submit_command(op: OperationId, command: CoreCommand)
    -> Result<Accepted, SubmitError>;

    async fn acquire_debug_lease(
        id: DebugLeaseId,
        owner: DebugLeaseOwner,
    ) -> Result<(), SubmitError>;
    async fn release_debug_lease(id: DebugLeaseId) -> Result<(), SubmitError>;

    /// Query an operation's phases and outcome. Survives the submitting client's death,
    /// so a reconnecting app can find out what happened. `None` if the id is unknown.
    async fn get_operation(op: OperationId) -> Option<OperationRecord>;
    /// A full-reset receipt, attested against the durable command identity.
    /// Confirmed receipts are returned only while canonical state still equals
    /// that reset's empty commit; an unrelated edit cannot confirm a reset.
    async fn get_reset_operation(op: OperationId) -> Option<OperationRecord>;

    /// Run a batch of fixed root probes (v5). No caller-chosen command or path exists.
    async fn collect_diagnostics(request: DiagnosticsRequest) -> DiagnosticsReport;

    /// Core-owned controlled run; reads reuse its result until explicit retry or invalidation.
    async fn request_diagnostic_run(force: bool) -> Result<DiagnosticRun, DiagnosticError>;
    /// Only the live, fixed Zygote worker process may claim/report a session.
    async fn framework_worker_step(
        request: FrameworkWorkerRequest,
    ) -> Result<Option<FrameworkWorkerTask>, DiagnosticError>;
    async fn ports_worker_step(
        request: PortsWorkerRequest,
    ) -> Result<Option<PortsFixtureSpec>, DiagnosticError>;
    async fn admit_native_worker(request: NativeWorkerRequest) -> Result<(), DiagnosticError>;
    async fn finish_diagnostic_worker(session: u64, core_epoch: u64)
    -> Result<(), DiagnosticError>;
    async fn join_diagnostic_worker() -> Result<Option<DiagnosticWorkerTask>, DiagnosticError>;
    async fn report_diagnostic_worker(
        report: DiagnosticWorkerReport,
    ) -> Result<(), DiagnosticError>;

    /// Start core's full-system logcat recording (v8). Idempotent per `session`: the same
    /// id while it records (or after it ended) returns its status; a different id while
    /// one records is [`LogcatRecordingError::Busy`]. Core stops it on its own caps.
    async fn start_logcat_recording(
        session: LogcatSessionId,
    ) -> Result<LogcatSessionStatus, LogcatRecordingError>;

    /// Stop `session` (if still running) and copy its file into the app's export dir.
    /// Idempotent: a repeated Stop returns the same status and re-delivers the file if the
    /// app already removed its copy.
    async fn stop_logcat_recording(
        session: LogcatSessionId,
    ) -> Result<LogcatSessionStatus, LogcatRecordingError>;

    /// The current or last session, if any (`file` is never set here). A finished session
    /// with `delivered: false` is a recording the app has not saved yet.
    async fn logcat_recording_status() -> Option<LogcatSessionStatus>;

    /// The app saved `session`'s recording (v9): core marks it delivered and deletes its
    /// file and the export copy. Idempotent; refused while the session still records.
    async fn ack_logcat_recording(
        session: LogcatSessionId,
    ) -> Result<LogcatSessionStatus, LogcatRecordingError>;

    /// Drop `session` (v9): stop it if it records (restoring debug logging), delete its
    /// files and forget it. Idempotent: an id core does not hold is already discarded.
    async fn discard_logcat_recording(session: LogcatSessionId)
    -> Result<(), LogcatRecordingError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round-trip through the codec that is actually on the wire (`serde_json`), not
    /// "serde works in general" — the exact gap that let a JSON-only shape ship on a
    /// bincode transport in floppa-vpn and break connects on device.
    fn survives<T>(what: &str, value: &T) -> T
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        let bytes = serde_json::to_vec(value).unwrap_or_else(|e| panic!("{what} encode: {e}"));
        serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{what} decode: {e}"))
    }

    fn sample_capacity_report() -> NativeCapacityReport {
        NativeCapacityReport {
            total: 162,
            capacity: 160,
            packages: vec![
                NativeCapacityPackage {
                    package: "com.cloned".into(),
                    uids: vec![10123, 1010123],
                },
                NativeCapacityPackage {
                    package: "com.example".into(),
                    uids: vec![10200],
                },
            ],
        }
    }

    /// Every argument and return type of every `VpnhideCore` method, every variant.
    mod wire_coverage {
        use super::*;
        use std::collections::{BTreeMap, BTreeSet};

        #[test]
        fn framework_payloads_keep_handle_identity_null_and_error() {
            use vpnhide_diagnostic_model::{
                ProbeError, Sample,
                framework::{
                    CapabilityFields, FrameworkObservation, FrameworkWorkerPhase, LinkFields,
                },
                framework_callbacks::{CallbackEvent, CallbackObservation, CallbackRegistration},
                framework_legacy::LegacyNetworkInfo,
            };
            let caps = CapabilityFields {
                vpn_transport: false,
                wifi_transport: true,
                not_vpn: true,
                vpn_transport_info: false,
            };
            let links = LinkFields {
                interface_name: Some("ipsec01".into()),
                ordinary_route: true,
                vpn_route: false,
            };
            let mut observation = FrameworkObservation::unavailable();
            observation.network_for_type = Sample::Value(Some(42));
            observation.vpn_capabilities = Sample::Value(None);
            observation.vpn_properties = Sample::Error(ProbeError::Timeout);
            observation.ordinary_capabilities = Sample::Value(Some(caps));
            observation.ordinary_properties = Sample::Value(Some(links.clone()));
            observation.active_network.capabilities = Sample::Value(Some(caps));
            observation.active_network.info = Sample::Value(Some(LegacyNetworkInfo {
                network_type: 17,
                state: "DISCONNECTED".into(),
                detailed_state: "DISCONNECTED".into(),
                fixture: false,
            }));
            observation.callbacks.push(CallbackObservation {
                registration: CallbackRegistration::Default,
                events: vec![
                    CallbackEvent::Available { handle: 42 },
                    CallbackEvent::Capabilities {
                        handle: 42,
                        value: caps,
                    },
                    CallbackEvent::Properties {
                        handle: 42,
                        value: links,
                    },
                    CallbackEvent::Lost { handle: 42 },
                ],
            });
            let req = FrameworkWorkerRequest {
                session: 1,
                core_epoch: 2,
                hook_sha256: "a".repeat(64),
                phase: FrameworkWorkerPhase::Revoked,
                previous: Some(observation),
            };
            assert_eq!(survives("framework observation", &req), req);
        }

        #[test]
        fn autonomous_arguments_results_and_refusals() {
            use vpnhide_diagnostic_model::*;
            let measurement = NativeMeasurement {
                routes: None,
                filesystem: None,
                sys_interfaces: None,
                proc_interfaces: None,
                addresses: None,
                binding: None,
                flags: Sample::Error(ProbeError::Errno(19)),
                mtu: Sample::Error(ProbeError::Timeout),
                ifaddrs: Sample::Value(vec![ObservedInterface {
                    name: "lo".into(),
                    index: Some(1),
                    ifaddrs: Some(IfaddrMetadata {
                        families: vec![2, 10],
                        flags: vec![73],
                        has_null_address: false,
                    }),
                }]),
                links: Sample::Error(ProbeError::Unsupported),
                ordinary_flags: Sample::Value(73),
                ordinary_mtu: Sample::Value(65536),
            };
            let task = DiagnosticWorkerTask {
                native_collector: vpnhide_diagnostic_model::NativeCollector::AndroidWorker,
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
            };
            let report = DiagnosticWorkerReport {
                session: 7,
                core_epoch: 9,
                native: vpnhide_diagnostic_model::WorkerNativeReport::Measured {
                    zygisk: Some(ZygiskHeartbeat::Reported {
                        generation: Some(2),
                        requested_hooks: 7,
                        installed_hooks: 5,
                    }),
                    native: Box::new(measurement),
                    twin: None,
                },
            };
            assert_eq!(survives("worker report", &report), report);
            for task in [None, Some(task)] {
                assert_eq!(survives("worker task", &task), task);
            }
            assert!(survives("force", &true));
            assert_eq!(
                survives("report acknowledgement", &Ok::<(), DiagnosticError>(())),
                Ok(())
            );
            for error in [
                DiagnosticError::Disabled,
                DiagnosticError::Busy,
                DiagnosticError::WrongProcess,
                DiagnosticError::Expired,
                DiagnosticError::StaleSession,
                DiagnosticError::Malformed,
            ] {
                let refusal: Result<DiagnosticRun, _> = Err(error);
                assert_eq!(survives("diagnostic refusal", &refusal), refusal);
            }
            for outcome in [
                DiagnosticOutcome::Running,
                DiagnosticOutcome::Infrastructure {
                    failure: vpnhide_diagnostic_model::DiagnosticFailure {
                        stage: vpnhide_diagnostic_model::DiagnosticStage::NativeFixture,
                        kind: vpnhide_diagnostic_model::DiagnosticFailureKind::Unavailable,
                        detail: "fixture unavailable".into(),
                    },
                    native: None,
                    cleanup_confirmed: None,
                },
                DiagnosticOutcome::Finished {
                    native: Some(ScopedNativeResult::Leaked {
                        checks: vec![NativeCheck::IoctlFlags],
                        incomplete: vec![ControlFailure::CleanupUnconfirmed],
                    }),
                },
                DiagnosticOutcome::Finished {
                    native: Some(ScopedNativeResult::Unverified {
                        reason: ControlFailure::MissingPositiveControl,
                        observed_leaks: vec![NativeCheck::Getifaddrs],
                    }),
                },
                DiagnosticOutcome::Finished {
                    native: Some(ScopedNativeResult::Proven {
                        checks: vec![NativeCheck::IoctlMtu],
                    }),
                },
            ] {
                let run = DiagnosticRun {
                    kernel_filters: None,
                    android_twin: None,
                    zygisk: report.native.zygisk(),
                    android_paths: Default::default(),
                    bind_request_denied: false,
                    link_request_denial: Some(vpnhide_diagnostic_model::LinkRequestDenial {
                        control_errno: 13,
                        protected_errno: 13,
                    }),
                    ports: Some(vpnhide_diagnostic_model::ScopedPortsResult {
                        proven: vpnhide_diagnostic_model::PortsVector::ALL.to_vec(),
                        ..Default::default()
                    }),
                    routes: None,
                    filesystem: None,
                    sys_interfaces: None,
                    proc_interfaces: None,
                    addresses: None,
                    binding: None,
                    session: u64::MAX,
                    framework: None,
                    fingerprint: DiagnosticFingerprint {
                        boot_id: "boot".into(),
                        core_epoch: 1,
                        policy_sha256: "a".repeat(64),
                        runtime_sha256: "b".repeat(64),
                        platform_sha256: Some("c".repeat(64)),
                    },
                    plan: DiagnosticPlan::supported(true),
                    outcome,
                    stale: true,
                };
                assert_eq!(survives("diagnostic run", &run), run);
                let snapshot = StateSnapshot {
                    autonomous_assessment: Some(run.assessment()),
                    autonomous_diagnostics: Some(run),
                    ..Default::default()
                };
                assert_eq!(survives("diagnostic publication", &snapshot), snapshot);
            }
        }

        #[test]
        fn ports_worker_steps_and_fixture_round_trip() {
            use vpnhide_diagnostic_model::{PortsSample::*, PortsWorkerPhase::*};
            for phase in [
                Prepared,
                Protected { before: [Echo; 4] },
                Revoked {
                    protected: [Refused, Echo, Unavailable, Refused],
                },
                Finished { revoked: [Echo; 4] },
            ] {
                let request = PortsWorkerRequest {
                    session: 9,
                    core_epoch: 11,
                    phase,
                };
                assert_eq!(survives("Ports worker phase", &request), request);
            }
            let result: Result<Option<PortsFixtureSpec>, DiagnosticError> =
                Ok(Some(PortsFixtureSpec {
                    ports: [49152, 49153, 49154, 49155],
                    challenge: [17; 16],
                }));
            assert_eq!(survives("Ports fixture", &result), result);
        }

        #[test]
        fn hello_arguments_and_result() {
            let hello = ClientHello {
                protocol: PROTOCOL_VERSION,
                build: "1.2.3".into(),
            };
            assert_eq!(survives("ClientHello", &hello), hello);
            for h in [
                Handshake::Compatible {
                    core_protocol: PROTOCOL_VERSION,
                    core_build: "9".into(),
                    epoch: u64::MAX,
                },
                Handshake::Incompatible { core_protocol: 2 },
            ] {
                assert_eq!(survives("Handshake", &h), h);
            }
        }

        /// A config that exercises every wire config type in one value.
        fn sample_config() -> CanonicalConfig {
            let app = AppConfig {
                java: true,
                java_hooks: Some(vec!["hookA".into()]),
                native: NativeRole {
                    enabled: true,
                    kernel: Some(vec!["k1".into(), "k2".into()]),
                    zygisk: None,
                },
                app_hiding: true,
                ports: true,
                port_policy: Some(PortPolicy {
                    mode: "custom".into(),
                    preset: Some("dev".into()),
                    rules: vec![PortRule {
                        protocol: PortProtocol::Tcp,
                        start: 8080,
                        end: 8090,
                    }],
                }),
                hidden: false,
            };
            CanonicalConfig {
                version: 1,
                debug: true,
                debug_switch: false,
                apps: BTreeMap::from([
                    ("com.example".to_owned(), app),
                    ("com.other".to_owned(), AppConfig::default()),
                ]),
                settings: Settings {
                    remember_superkey: true,
                    optional_features: BTreeSet::from(["fs".to_owned()]),
                    auto_hide_vpn_services: true,
                    auto_hide_vpn_name: false,
                    auto_hide_excluded_packages: BTreeSet::from(["com.bank".to_owned()]),
                    auto_hidden_packages: BTreeSet::from(["com.x".to_owned()]),
                    russian_apps: RussianAppRule {
                        roles: BTreeSet::from([AutomaticRole::Java]),
                        excluded: BTreeMap::from([(
                            "ru.example".into(),
                            BTreeSet::from([AutomaticRole::Native]),
                        )]),
                    },
                },
            }
        }

        #[test]
        fn state_since_arguments_and_result() {
            assert_eq!(survives("epoch", &u64::MAX), u64::MAX);
            for config in [None, Some(sample_config())] {
                let published = Published {
                    epoch: u64::MAX,
                    revision: 7,
                    snapshot: StateSnapshot {
                        backend_choice: None,
                        maintenance: None,
                        maintenance_guard: crate::recovery::MaintenanceGuard::NativeUncertain,
                        autonomous_diagnostics: None,
                        autonomous_assessment: None,
                        config,
                        config_revision: 5,
                        operations_in_flight: vec![OperationId(1), OperationId(u64::MAX)],
                        mutation_held: true,
                        runtime: Runtime {
                            native: NativeRuntime {
                                observation: NativeObservation {
                                    kpm_observation_error: Some("KPM inventory unavailable".into()),
                                    kpm_inventory_only: false,
                                    owner: ObservedOwner::Live(NativeRuntimeStatus {
                                        backend: NativeBackend::Builtin,
                                        kernel_version: 1,
                                        installed_hooks: 3,
                                        status_error: 0,
                                    }),
                                    installed: vec![NativeBackend::Builtin, NativeBackend::Zygisk],
                                },
                                boot: Some(sample_boot(sample_outcomes()[0].clone())),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        debug_lease: true,
                        startup_error: None,
                        storage_fault: None,
                        debug_leases: vec![DebugLease {
                            id: DebugLeaseId(7),
                            owner: DebugLeaseOwner::Forensic,
                            expires_at_ms: u64::MAX,
                        }],
                        operations: Vec::new(),
                        held_resources: vec![ConfigPhase::Native],
                    },
                };
                assert_eq!(survives("Published", &published), published);
            }
        }

        fn sample_outcomes() -> Vec<NativeBootOutcome> {
            vec![
                NativeBootOutcome::Selected {
                    backend: NativeBackend::Kmod,
                    mode: SelectionMode::Loaded,
                    filesystem_hiding: Some(true),
                },
                NativeBootOutcome::Selected {
                    backend: NativeBackend::Builtin,
                    mode: SelectionMode::Adopted,
                    filesystem_hiding: None,
                },
                NativeBootOutcome::Conflict {
                    installed: vec![NativeBackend::Kmod, NativeBackend::Kpm],
                    live: vec![NativeBackend::Builtin],
                    staged: vec![NativeBackend::Zygisk],
                },
                NativeBootOutcome::AwaitingAuthentication { detail: "a".into() },
                NativeBootOutcome::KpmUnverifiable { detail: "b".into() },
                NativeBootOutcome::KpmIncompatible {
                    found: Some("1.1.1".into()),
                    minimum: "1.2.0".into(),
                    detail: "too old".into(),
                },
                NativeBootOutcome::KpmIncompatible {
                    found: None,
                    minimum: "1.2.0".into(),
                    detail: "no status".into(),
                },
                NativeBootOutcome::UnsupportedKernel {
                    backend: NativeBackend::Kpm,
                    uname: "6.18".into(),
                    detail: "c".into(),
                },
                NativeBootOutcome::MissingArtifact {
                    backend: NativeBackend::Kmod,
                    path: "/x.ko".into(),
                },
                NativeBootOutcome::LoadFailed {
                    backend: NativeBackend::Kmod,
                    exit: Some(1),
                    stderr: "Key was rejected by service".into(),
                    dmesg_tail: vec!["vpnhide: x".into()],
                    kprobes: Some(true),
                    kretprobes: None,
                    signature_rejected: true,
                },
                NativeBootOutcome::ForeignOwner { id: 0x99 },
                NativeBootOutcome::NoBackend,
                NativeBootOutcome::Unknown { detail: "e".into() },
                NativeBootOutcome::Selected {
                    backend: NativeBackend::Zygisk,
                    mode: SelectionMode::Authorized,
                    filesystem_hiding: None,
                },
            ]
        }

        fn sample_boot(outcome: NativeBootOutcome) -> NativeBootStatus {
            NativeBootStatus {
                selection_evidence: None,
                selection_conflict: None,
                boot_id: "b-1".into(),
                decided_epoch: 7,
                decided_at_ms: 1,
                updated_at_ms: 2,
                outcome,
                installed: vec![NativeBackend::Kmod],
                live: vec![NativeBackend::Kpm],
                staged: vec![NativeBackend::Zygisk],
                kmod: Some(KmodBootReport {
                    kprobes: Some(true),
                    kretprobes: Some(false),
                    gki_variant: "android14-6.1".into(),
                    version: "2.0.0".into(),
                    uname: "6.1.0".into(),
                }),
                zygisk_targets: ZygiskTargets::Retired,
                obsolete_modules: vec!["vpnhide_ports".into()],
            }
        }

        #[test]
        fn native_delivery_detail_survives_without_changing_boot() {
            for detail in [
                NativeDeliveryDetail::Capacity(sample_capacity_report()),
                NativeDeliveryDetail::Message("short write".into()),
            ] {
                let attempt = DeliveryAttempt {
                    id: DeliveryId::Direct(8),
                    config_revision: 9,
                    unsuccessful_request: None,
                    detail: Some(detail),
                };
                assert_eq!(survives("DeliveryAttempt", &attempt), attempt);
            }
        }

        #[test]
        fn native_boot_status_every_variant() {
            for outcome in sample_outcomes() {
                let status = sample_boot(outcome);
                assert_eq!(survives("NativeBootStatus", &status), status);
            }
            for targets in [
                ZygiskTargets::NotInstalled,
                ZygiskTargets::Pending,
                ZygiskTargets::Published,
                ZygiskTargets::Retired,
                ZygiskTargets::RetireFailed { detail: "x".into() },
            ] {
                assert_eq!(survives("ZygiskTargets", &targets), targets);
            }
            for source in [PortsSource::Boot, PortsSource::BootRetry, PortsSource::Edit] {
                assert_eq!(survives("PortsSource", &source), source);
            }
            assert_eq!(NativeRuntime::default().selected(), None);
        }

        /// Independent JSON fixture for the startup portion of the snapshot.
        /// The APK receives the typed UniFFI projection.
        #[test]
        fn native_boot_status_matches_app_fixture() {
            let mut all: Vec<NativeBootStatus> =
                sample_outcomes().into_iter().map(sample_boot).collect();
            let mut retire = sample_boot(NativeBootOutcome::NoBackend);
            retire.zygisk_targets = ZygiskTargets::RetireFailed {
                detail: "read-only".into(),
            };
            retire.kmod = None;
            all.push(retire);
            let json = serde_json::to_string_pretty(&all).unwrap() + "\n";
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/core-rpc/native-boot-status.json"
            );
            if std::env::var_os("VPNHIDE_UPDATE_FIXTURES").is_some() {
                std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
                std::fs::write(path, &json).unwrap();
            }
            assert_eq!(std::fs::read_to_string(path).unwrap(), json);
        }

        #[test]
        fn config_edit_and_durable_admission_types() {
            let edits = [
                ConfigEdit::RussianApps {
                    roles: BTreeSet::from([AutomaticRole::Native, AutomaticRole::Ports]),
                    existing: ExistingApps::Include,
                },
                ConfigEdit::Batch {
                    edits: vec![ConfigEdit::Toggle {
                        field: ConfigToggle::DebugSwitch,
                        enabled: true,
                    }],
                },
                ConfigEdit::Toggle {
                    field: ConfigToggle::Debug,
                    enabled: true,
                },
                ConfigEdit::SettingSet {
                    field: ConfigSetField::AutoHideExcludedPackages,
                    values: BTreeSet::from(["com.bank".to_owned()]),
                },
                ConfigEdit::App {
                    pkg: "com.example".into(),
                    field: ConfigAppField::Native,
                    value: sample_config().apps["com.example"].clone(),
                },
                ConfigEdit::RemoveApp {
                    pkg: "com.example".into(),
                },
                ConfigEdit::Replace {
                    config: sample_config(),
                },
                ConfigEdit::RepairActivation,
            ];
            for edit in edits {
                assert_eq!(survives("ConfigEdit", &edit), edit);
            }
            assert_eq!(
                survives("BaseRef", &BaseRef { revision: 3 }),
                BaseRef { revision: 3 }
            );
            let ok: Result<Accepted, SubmitError> = Ok(Accepted { op: OperationId(5) });
            assert_eq!(survives("Accepted", &ok), ok);
            for err in [
                SubmitError::Conflict {
                    field: "apps.x.native".into(),
                },
                SubmitError::IdReused,
                SubmitError::Unavailable,
                SubmitError::Rejected {
                    reason: "oversized".into(),
                },
                SubmitError::NativeCapacityExceeded(sample_capacity_report()),
            ] {
                let refused: Result<Accepted, SubmitError> = Err(err.clone());
                assert_eq!(survives("SubmitError", &refused), refused);
            }
        }

        #[test]
        fn diagnostics_arguments_and_result() {
            let probes = vec![
                DiagnosticProbe::RootSnapshot { packages: true },
                DiagnosticProbe::DebugSnapshot,
                DiagnosticProbe::HookCounters,
                DiagnosticProbe::Dmesg,
                DiagnosticProbe::LogcatAppTags,
                DiagnosticProbe::LogcatLsposedBoot,
                DiagnosticProbe::KernelPartitions,
                DiagnosticProbe::KernelImages,
                DiagnosticProbe::JavaHookArtifacts {
                    include_files: false,
                },
                DiagnosticProbe::JavaHookArtifacts {
                    include_files: true,
                },
                DiagnosticProbe::LsposedModulesDb,
                DiagnosticProbe::GroundTruthChecks,
            ];
            let request = DiagnosticsRequest {
                probes: probes.clone(),
                clear_dmesg: true,
            };
            assert_eq!(survives("DiagnosticsRequest", &request), request);
            let report = DiagnosticsReport {
                outputs: probes
                    .into_iter()
                    .map(|probe| ProbeOutput {
                        probe,
                        exit: 0,
                        output: "x".into(),
                        file: Some("/d/f".into()),
                        artifacts: vec!["/d/a".into()],
                        truncated: true,
                    })
                    .collect(),
                dmesg_cleared: true,
            };
            assert_eq!(survives("DiagnosticsReport", &report), report);
        }

        #[test]
        fn root_effect_arguments_and_result() {
            for effect in [
                RootEffect::SetSuperkey {
                    superkey: "k".into(),
                },
                RootEffect::ClearSuperkey,
                RootEffect::DeleteLegacyConfig,
                RootEffect::FullReset,
            ] {
                assert_eq!(survives("RootEffect", &effect), effect);
            }
            for result in [
                Ok(()),
                Err(EffectError::Invalid("x".into())),
                Err(EffectError::Busy),
                Err(EffectError::Failed("y".into())),
            ] {
                assert_eq!(survives("effect result", &result), result);
            }
        }

        #[test]
        fn field_edits_cannot_enter_the_durable_command_lane() {
            let legacy = serde_json::json!({
                "kind":"edit", "base":{"revision":1},
                "edit":{"toggle":{"field":"debug","enabled":true}}
            });
            assert!(serde_json::from_value::<CoreCommand>(legacy).is_err());
        }

        #[test]
        fn command_and_lease_arguments_and_results() {
            let base = BaseRef { revision: 7 };
            for command in [
                CoreCommand::RecoverActivation { base },
                CoreCommand::SetSuperkey {
                    base,
                    remember: false,
                    superkey: "test".into(),
                },
                CoreCommand::ClearSuperkey { base },
                CoreCommand::Import {
                    base,
                    config: sample_config(),
                    cleanup_legacy: true,
                },
                CoreCommand::MigrateLegacy {
                    base,
                    mode: LegacyImportMode::Merge,
                },
                CoreCommand::MigrateLegacy {
                    base,
                    mode: LegacyImportMode::Replace,
                },
                CoreCommand::MigrateLegacy {
                    base,
                    mode: LegacyImportMode::Bootstrap,
                },
                CoreCommand::CleanupLegacy,
                CoreCommand::ImportLegacyTargets { base },
                CoreCommand::FullReset,
            ] {
                assert_eq!(survives("CoreCommand", &command), command);
            }
            for owner in [DebugLeaseOwner::Forensic, DebugLeaseOwner::Logcat] {
                let lease = DebugLease {
                    id: DebugLeaseId(u64::MAX),
                    owner,
                    expires_at_ms: u64::MAX,
                };
                assert_eq!(survives("DebugLease", &lease), lease);
            }
            for result in [
                Err(SubmitError::Expired),
                Err(SubmitError::Busy),
                Ok(Accepted { op: OperationId(8) }),
            ] {
                assert_eq!(survives("command admission", &result), result);
            }
        }

        #[test]
        fn logcat_recording_arguments_and_results() {
            let id = LogcatSessionId(u64::MAX);
            assert_eq!(survives("LogcatSessionId", &id), id);
            let states = [
                LogcatSessionState::Recording,
                LogcatSessionState::Stopped,
                LogcatSessionState::AutoStopped {
                    reason: LogcatAutoStopReason::SizeCap,
                },
                LogcatSessionState::AutoStopped {
                    reason: LogcatAutoStopReason::DurationCap,
                },
                LogcatSessionState::AutoStopped {
                    reason: LogcatAutoStopReason::LogcatExited,
                },
                LogcatSessionState::AutoStopped {
                    reason: LogcatAutoStopReason::CoreRestarted,
                },
                LogcatSessionState::AutoStopped {
                    reason: LogcatAutoStopReason::ClockUnavailable,
                },
            ];
            let restores = [
                LogcatDebugRestore::Held,
                LogcatDebugRestore::Pending,
                LogcatDebugRestore::Restored,
                LogcatDebugRestore::UserChoice,
            ];
            for (n, state) in states.into_iter().enumerate() {
                let status = LogcatSessionStatus {
                    session: LogcatSessionId(n as u64 + 1),
                    state,
                    started_at_ms: 1,
                    duration_ms: 2,
                    bytes: 3,
                    truncated: n % 2 == 0,
                    max_bytes: 4,
                    max_duration_ms: 5,
                    logcat_exit: (n == 4).then_some(1),
                    file: (n > 0).then(|| "/d/logcat-session-1.txt".to_owned()),
                    delivered: n == 2,
                    debug: (n > 0).then(|| LogcatDebugLease {
                        previous_debug: n % 2 == 0,
                        previous_debug_switch: n == 3,
                        restore: restores[n % restores.len()],
                    }),
                };
                let ok: Result<LogcatSessionStatus, LogcatRecordingError> = Ok(status.clone());
                assert_eq!(survives("logcat result", &ok), ok);
                assert_eq!(
                    survives("logcat status", &Some(status.clone())),
                    Some(status)
                );
            }
            for err in [
                LogcatRecordingError::Busy {
                    running: LogcatSessionId(7),
                },
                LogcatRecordingError::UnknownSession,
                LogcatRecordingError::Disabled,
                LogcatRecordingError::Invalid("zero".into()),
                LogcatRecordingError::Failed("spawn".into()),
            ] {
                let refused: Result<LogcatSessionStatus, LogcatRecordingError> = Err(err);
                assert_eq!(survives("logcat error", &refused), refused);
            }
            let none: Option<LogcatSessionStatus> = None;
            assert_eq!(survives("no session", &none), none);
            for discarded in [Ok(()), Err(LogcatRecordingError::Disabled)] {
                assert_eq!(survives("discard result", &discarded), discarded);
            }
            // v8 statuses without the v9 fields still decode.
            let v8: LogcatSessionStatus = serde_json::from_str(
                r#"{"session":1,"state":{"kind":"stopped"},"started_at_ms":1,"duration_ms":2,"bytes":3,"max_bytes":4,"max_duration_ms":5}"#,
            )
            .unwrap();
            assert!(!v8.delivered);
            assert_eq!(v8.debug, None);
        }

        /// The app parses this exact JSON (Kotlin `CoreLogcatRecordingTest`).
        #[test]
        fn logcat_session_status_matches_app_fixture() {
            let all = vec![
                LogcatSessionStatus {
                    session: LogcatSessionId(42),
                    state: LogcatSessionState::Recording,
                    started_at_ms: 1_760_000_000_000,
                    duration_ms: 1500,
                    bytes: 4096,
                    truncated: false,
                    max_bytes: 64 << 20,
                    max_duration_ms: 1_800_000,
                    logcat_exit: None,
                    file: None,
                    delivered: false,
                    debug: Some(LogcatDebugLease {
                        previous_debug: false,
                        previous_debug_switch: false,
                        restore: LogcatDebugRestore::Held,
                    }),
                },
                LogcatSessionStatus {
                    session: LogcatSessionId(43),
                    state: LogcatSessionState::AutoStopped {
                        reason: LogcatAutoStopReason::SizeCap,
                    },
                    started_at_ms: 1_760_000_000_000,
                    duration_ms: 600_000,
                    bytes: 64 << 20,
                    truncated: true,
                    max_bytes: 64 << 20,
                    max_duration_ms: 1_800_000,
                    logcat_exit: None,
                    file: Some(
                        "/data/user_de/0/x/vpnhide-core-export/logcat-session-43.txt".into(),
                    ),
                    delivered: false,
                    debug: Some(LogcatDebugLease {
                        previous_debug: false,
                        previous_debug_switch: false,
                        restore: LogcatDebugRestore::UserChoice,
                    }),
                },
                LogcatSessionStatus {
                    session: LogcatSessionId(44),
                    state: LogcatSessionState::AutoStopped {
                        reason: LogcatAutoStopReason::LogcatExited,
                    },
                    started_at_ms: 1,
                    duration_ms: 2,
                    bytes: 3,
                    truncated: false,
                    max_bytes: 64 << 20,
                    max_duration_ms: 1_800_000,
                    logcat_exit: Some(1),
                    file: None,
                    delivered: true,
                    debug: None,
                },
                LogcatSessionStatus {
                    session: LogcatSessionId(45),
                    state: LogcatSessionState::AutoStopped {
                        reason: LogcatAutoStopReason::CoreRestarted,
                    },
                    started_at_ms: 1,
                    duration_ms: 900_000,
                    bytes: 1 << 20,
                    truncated: false,
                    max_bytes: 64 << 20,
                    max_duration_ms: 1_800_000,
                    logcat_exit: None,
                    file: None,
                    delivered: false,
                    debug: Some(LogcatDebugLease {
                        previous_debug: false,
                        previous_debug_switch: false,
                        restore: LogcatDebugRestore::Restored,
                    }),
                },
            ];
            let json = serde_json::to_string_pretty(&all).unwrap() + "\n";
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/core-rpc/logcat-session-status.json"
            );
            if std::env::var_os("VPNHIDE_UPDATE_FIXTURES").is_some() {
                std::fs::write(path, &json).unwrap();
            }
            assert_eq!(std::fs::read_to_string(path).unwrap(), json);
        }

        #[test]
        fn get_operation_result() {
            let none: Option<OperationRecord> = None;
            assert_eq!(survives("no record", &none), none);
            let phases = [
                ConfigPhase::Persist,
                ConfigPhase::Secret,
                ConfigPhase::Cleanup,
                ConfigPhase::Native,
                ConfigPhase::Ports,
            ];
            let outcomes = [
                PhaseOutcome::NotAttempted,
                PhaseOutcome::Running,
                PhaseOutcome::Confirmed,
                PhaseOutcome::FailedKnown,
                PhaseOutcome::Unknown,
            ];
            let record = Some(OperationRecord {
                op: OperationId(9),
                phases: phases
                    .into_iter()
                    .zip(outcomes)
                    .map(|(phase, outcome)| PhaseRecord { phase, outcome })
                    .collect(),
                settled: Some(PhaseOutcome::FailedKnown),
                ports: Some(PortsFamilyReport {
                    ipv4: FamilyApplyOutcome::Confirmed,
                    ipv6: FamilyApplyOutcome::FailedKnown,
                    target_count: 1,
                }),
            });
            assert_eq!(survives("OperationRecord", &record), record);
        }
    }
}
