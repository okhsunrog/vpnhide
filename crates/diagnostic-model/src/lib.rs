//! Unprivileged diagnostic contracts and evidence evaluation. No fixture writes,
//! Android/root orchestration or inference from a successfully-installed mask.

use serde::{Deserialize, Serialize};

mod binding;
pub use binding::*;
mod address;
pub use address::*;
mod assessment;
pub use assessment::*;
mod coverage;
pub use coverage::*;
mod kernel_filters;
pub use kernel_filters::*;
mod route;
pub use route::*;
mod rule;
pub use rule::*;
mod ports_fixture;
pub use ports_fixture::*;
mod proc_interfaces;
pub use proc_interfaces::*;
mod sys_interfaces;
pub use sys_interfaces::*;
mod filesystem;
pub use filesystem::*;
pub mod framework;
pub mod framework_callbacks;
pub mod framework_default;
pub mod framework_legacy;
pub mod framework_packages;
pub mod framework_pending;
mod run;
pub use run::*;

pub const MAX_INTERFACES: usize = 256;

/// Independent userspace-library and kernel-syscall read paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeReadActor {
    Libc,
    Syscall,
}
impl NativeReadActor {
    pub const ALL: [Self; 2] = [Self::Libc, Self::Syscall];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileReadStage {
    Open,
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileReadDenial {
    pub stage: FileReadStage,
    pub errno: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProbeError {
    Errno(i32),
    GetlinkSendDenied(i32),
    // Keep the original tag for RPC 53 clients. This also identifies a
    // directory open denied before any entries could be returned.
    #[serde(rename = "proc_permission_denied")]
    FilePermissionDenied(FileReadDenial),
    Timeout,
    Malformed,
    TooLarge,
    Unsupported,
}

impl ProbeError {
    fn file_read_denial(&self) -> Option<FileReadDenial> {
        match self {
            // Linux EPERM and EACCES.
            Self::FilePermissionDenied(denial) if matches!(denial.errno, 1 | 13) => Some(*denial),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Sample<T> {
    Value(T),
    Error(ProbeError),
}

impl<T> Sample<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::Error(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceId {
    pub name: String,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedInterface {
    pub name: String,
    pub index: Option<u32>,
    pub ifaddrs: Option<IfaddrMetadata>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IfaddrMetadata {
    pub families: Vec<u16>,
    pub flags: Vec<u32>,
    pub has_null_address: bool,
}

impl ObservedInterface {
    pub fn matches(&self, id: &InterfaceId) -> bool {
        self.name == id.name && self.index == Some(id.index)
    }
}
impl From<InterfaceId> for ObservedInterface {
    fn from(id: InterfaceId) -> Self {
        Self {
            name: id.name,
            index: Some(id.index),
            ifaddrs: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrdinaryControl {
    pub interface: InterfaceId,
    pub flags: u32,
    pub mtu: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeFixtureSpec {
    pub session: u64,
    pub interface: InterfaceId,
    pub flags: u32,
    pub mtu: u32,
    pub ordinary: OrdinaryControl,
}

impl NativeFixtureSpec {
    /// The session here is the fixture's own, including the derived twin session.
    pub fn generated_name(session: u64, twin: bool) -> String {
        let prefix = if twin { "vht" } else { "tun" };
        format!("{prefix}{:012x}", session & 0xffff_ffff_ffff)
    }

    pub fn valid_name(name: &str, twin: bool) -> bool {
        let prefix = if twin { "vht" } else { "tun" };
        name.len() == 15
            && name.starts_with(prefix)
            && name[3..]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    }

    pub fn twin_session(session: u64) -> u64 {
        (session ^ (1 << 16)) | (1 << 63)
    }

    pub fn valid(&self) -> bool {
        self.valid_named(false)
    }

    pub fn valid_twin(&self) -> bool {
        self.valid_named(true) && self.interface.name == Self::generated_name(self.session, true)
    }

    fn valid_named(&self, twin: bool) -> bool {
        self.session != 0
            && self.interface.index > 0
            && self.interface.index <= i32::MAX as u32
            && Self::valid_name(&self.interface.name, twin)
            && self.flags & 1 == 0
            && self.mtu > 0
            && self.mtu <= i32::MAX as u32
            && self.ordinary.interface.name == "lo"
            && self.ordinary.interface.index > 0
            && self.ordinary.interface.index != self.interface.index
            && self.ordinary.mtu > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeMeasurement {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<RouteMeasurement>,
    #[serde(default)]
    pub filesystem: Option<FilesystemMeasurement>,
    #[serde(default)]
    pub sys_interfaces: Option<SysInterfaceMeasurement>,
    #[serde(default)]
    pub proc_interfaces: Option<ProcInterfaceMeasurement>,
    #[serde(default)]
    pub addresses: Option<AddressMeasurement>,
    #[serde(default)]
    pub binding: Option<BindMeasurement>,
    pub flags: Sample<u32>,
    pub mtu: Sample<u32>,
    pub ifaddrs: Sample<Vec<ObservedInterface>>,
    pub links: Sample<Vec<ObservedInterface>>,
    pub ordinary_flags: Sample<u32>,
    pub ordinary_mtu: Sample<u32>,
}

impl NativeMeasurement {
    pub fn unavailable(error: ProbeError) -> Self {
        Self {
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            flags: Sample::Error(error.clone()),
            mtu: Sample::Error(error.clone()),
            ifaddrs: Sample::Error(error.clone()),
            links: Sample::Error(error.clone()),
            ordinary_flags: Sample::Error(error.clone()),
            ordinary_mtu: Sample::Error(error),
        }
    }
    /// Validate the worker report against the route fixture Core actually issued.
    pub fn bounded_for_routes(&self, spec: Option<&RouteFixtureSpec>) -> bool {
        self.bounded()
            && self
                .routes
                .as_ref()
                .is_none_or(|routes| spec.is_some_and(|spec| routes.scoped_for(spec)))
    }

    pub fn bounded(&self) -> bool {
        self.routes
            .as_ref()
            .is_none_or(RouteMeasurement::bounded_scoped)
            && self
                .filesystem
                .as_ref()
                .is_none_or(FilesystemMeasurement::bounded)
            && self
                .sys_interfaces
                .as_ref()
                .is_none_or(SysInterfaceMeasurement::bounded)
            && self
                .proc_interfaces
                .as_ref()
                .is_none_or(ProcInterfaceMeasurement::bounded)
            && self
                .addresses
                .as_ref()
                .is_none_or(AddressMeasurement::bounded)
            && self.binding.as_ref().is_none_or(BindMeasurement::bounded)
            && [&self.ifaddrs, &self.links].into_iter().all(|sample| {
                sample.value().is_none_or(|entries| {
                    entries.len() <= MAX_INTERFACES
                        && coherent(entries)
                        && entries.iter().all(|e| {
                            !e.name.is_empty()
                                && e.name.len() <= 15
                                && e.name.is_ascii()
                                && !e.name.bytes().any(|b| b.is_ascii_control())
                                && e.index.is_none_or(|i| i > 0 && i <= i32::MAX as u32)
                                && e.ifaddrs
                                    .as_ref()
                                    .is_none_or(|m| m.families.len() <= 32 && m.flags.len() <= 8)
                        })
                })
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeCheck {
    IoctlFlags,
    IoctlMtu,
    Getifaddrs,
    NetlinkGetlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlFailure {
    InvalidSpec,
    MissingNegativeControl,
    MissingPositiveControl,
    FixtureChanged,
    OrdinaryObjectsChanged,
    ProbeUnavailable,
    CleanupUnconfirmed,
    NetlinkLinkRequestDenied,
    ProcRouteRequestDenied,
    ProcInterfaceRequestDenied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeControlIssue<C> {
    pub check: Option<C>,
    pub reason: ControlFailure,
}

pub(crate) fn native_control_reasons<C>(issues: &[NativeControlIssue<C>]) -> Vec<ControlFailure> {
    let mut reasons = Vec::new();
    for issue in issues {
        if !reasons.contains(&issue.reason) {
            reasons.push(issue.reason);
        }
    }
    reasons
}

/// Later observations qualify proof, never erase an earlier qualified leak.
/// Unavailable data and the affected control remain separate failure facts.
pub(crate) fn later_control_failures<T>(
    sample: Option<T>,
    failure: ControlFailure,
    valid: impl FnOnce(&T) -> bool,
) -> impl Iterator<Item = ControlFailure> {
    let unavailable = sample.is_none();
    let invalid = sample.as_ref().is_none_or(|value| !valid(value));
    [
        unavailable.then_some(ControlFailure::ProbeUnavailable),
        invalid.then_some(failure),
    ]
    .into_iter()
    .flatten()
}

/// A scoped interface-only result. This cannot establish the whole required
/// native/framework plan or refresh older game-process hook generations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScopedNativeResult {
    Proven {
        checks: Vec<NativeCheck>,
    },
    Leaked {
        checks: Vec<NativeCheck>,
        incomplete: Vec<ControlFailure>,
    },
    Unverified {
        reason: ControlFailure,
        observed_leaks: Vec<NativeCheck>,
    },
}

fn absent_value(value: &Sample<u32>) -> bool {
    // ENODEV / ENXIO mimic an absent interface. Permission failures are not
    // successful hiding and arbitrary invalid-argument errors are not controls.
    matches!(value, Sample::Error(ProbeError::Errno(19 | 6)))
}

fn absent_lists(spec: &NativeFixtureSpec, observation: &NativeMeasurement) -> bool {
    [&observation.ifaddrs, &observation.links]
        .into_iter()
        .all(|sample| {
            sample.value().is_some_and(|entries| {
                entries.iter().all(|entry| {
                    entry.name != spec.interface.name && entry.index != Some(spec.interface.index)
                })
            })
        })
}

fn ordinary_preserved(spec: &NativeFixtureSpec, observation: &NativeMeasurement) -> bool {
    observation.ordinary_flags.value() == Some(&spec.ordinary.flags)
        && observation.ordinary_mtu.value() == Some(&spec.ordinary.mtu)
        && [&observation.ifaddrs, &observation.links]
            .into_iter()
            .all(|sample| {
                sample.value().is_some_and(|entries| {
                    entries.iter().any(|e| e.matches(&spec.ordinary.interface))
                })
            })
}

fn positive(spec: &NativeFixtureSpec, observation: &NativeMeasurement) -> bool {
    observation.flags.value() == Some(&spec.flags)
        && observation.mtu.value() == Some(&spec.mtu)
        && [&observation.ifaddrs, &observation.links]
            .into_iter()
            .all(|sample| {
                sample
                    .value()
                    .is_some_and(|entries| entries.iter().any(|e| e.matches(&spec.interface)))
            })
        && ordinary_preserved(spec, observation)
}

fn native_control_visible(
    spec: &NativeFixtureSpec,
    raw: &NativeMeasurement,
    check: NativeCheck,
) -> bool {
    match check {
        NativeCheck::IoctlFlags => {
            raw.flags.value() == Some(&spec.flags)
                && raw.ordinary_flags.value() == Some(&spec.ordinary.flags)
        }
        NativeCheck::IoctlMtu => {
            raw.mtu.value() == Some(&spec.mtu)
                && raw.ordinary_mtu.value() == Some(&spec.ordinary.mtu)
        }
        NativeCheck::Getifaddrs | NativeCheck::NetlinkGetlink => {
            let sample = if check == NativeCheck::Getifaddrs {
                &raw.ifaddrs
            } else {
                &raw.links
            };
            sample.value().is_some_and(|entries| {
                entries.iter().any(|e| e.matches(&spec.interface))
                    && entries.iter().any(|e| e.matches(&spec.ordinary.interface))
            })
        }
    }
}

pub fn cleanup_confirmed(spec: &NativeFixtureSpec, observation: &NativeMeasurement) -> bool {
    (spec.valid() || spec.valid_twin())
        && observation.bounded()
        && absent_value(&observation.flags)
        && absent_value(&observation.mtu)
        && absent_lists(spec, observation)
        && ordinary_preserved(spec, observation)
}

fn coherent(entries: &[ObservedInterface]) -> bool {
    let mut names = std::collections::BTreeSet::new();
    let mut indices = std::collections::BTreeSet::new();
    entries
        .iter()
        .all(|e| names.insert(e.name.as_str()) && e.index.is_none_or(|i| indices.insert(i)))
}

pub fn evaluate_native_fixture(
    spec: &NativeFixtureSpec,
    negative: &NativeMeasurement,
    root_start: &NativeMeasurement,
    worker: &NativeMeasurement,
    root_end: &NativeMeasurement,
    cleanup: &NativeMeasurement,
) -> ScopedNativeResult {
    let unknown = |reason| ScopedNativeResult::Unverified {
        reason,
        observed_leaks: Vec::new(),
    };
    if !spec.valid()
        || [negative, root_start, worker]
            .into_iter()
            .any(|o| !o.bounded())
    {
        return unknown(ControlFailure::InvalidSpec);
    }
    if !absent_value(&negative.flags)
        || !absent_value(&negative.mtu)
        || !absent_lists(spec, negative)
        || !ordinary_preserved(spec, negative)
    {
        return unknown(ControlFailure::MissingNegativeControl);
    }
    if !positive(spec, root_start) {
        return unknown(ControlFailure::MissingPositiveControl);
    }
    let mut incomplete = Vec::new();
    let mut problem = |reason| {
        if !incomplete.contains(&reason) {
            incomplete.push(reason);
        }
    };
    let cleaned = cleanup_confirmed(spec, cleanup);
    if !cleaned {
        problem(ControlFailure::CleanupUnconfirmed);
    }
    let mut proven = Vec::new();
    let mut leaked = Vec::new();
    for (check, sample, ordinary, expected) in [
        (
            NativeCheck::IoctlFlags,
            &worker.flags,
            &worker.ordinary_flags,
            spec.ordinary.flags,
        ),
        (
            NativeCheck::IoctlMtu,
            &worker.mtu,
            &worker.ordinary_mtu,
            spec.ordinary.mtu,
        ),
    ] {
        if sample.value().is_some() {
            leaked.push(check);
        }
        match ordinary.value() {
            None => problem(ControlFailure::ProbeUnavailable),
            Some(value) if *value != expected => problem(ControlFailure::OrdinaryObjectsChanged),
            Some(_) if absent_value(sample) => proven.push(check),
            Some(_) if sample.value().is_none() => problem(ControlFailure::ProbeUnavailable),
            Some(_) => (),
        }
    }
    for (check, sample) in [
        (NativeCheck::Getifaddrs, &worker.ifaddrs),
        (NativeCheck::NetlinkGetlink, &worker.links),
    ] {
        if let Some(entries) = sample.value() {
            let exposed = entries
                .iter()
                .any(|e| e.name == spec.interface.name || e.index == Some(spec.interface.index));
            if exposed {
                leaked.push(check);
            }
            if entries.iter().any(|e| e.index.is_none()) {
                problem(ControlFailure::ProbeUnavailable);
            } else if !entries.iter().any(|e| e.matches(&spec.ordinary.interface)) {
                problem(ControlFailure::OrdinaryObjectsChanged);
            } else if !exposed {
                proven.push(check);
            }
        } else {
            problem(ControlFailure::ProbeUnavailable);
        }
    }
    if [root_end, cleanup].into_iter().any(|o| !o.bounded()) {
        // A malformed later control withholds proof, but cannot erase an exact
        // worker leak already qualified by bounded negative/start controls.
        return ScopedNativeResult::Unverified {
            reason: ControlFailure::InvalidSpec,
            observed_leaks: leaked,
        };
    }
    if !positive(spec, root_end) {
        return ScopedNativeResult::Unverified {
            reason: ControlFailure::FixtureChanged,
            observed_leaks: leaked,
        };
    }
    if !leaked.is_empty() {
        return ScopedNativeResult::Leaked {
            checks: leaked,
            incomplete,
        };
    }
    if cleaned && !proven.is_empty() {
        return ScopedNativeResult::Proven { checks: proven };
    }
    if let Some(reason) = incomplete.first() {
        return unknown(*reason);
    }
    unknown(ControlFailure::ProbeUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spec() -> NativeFixtureSpec {
        NativeFixtureSpec {
            session: 1,
            interface: InterfaceId {
                name: "tun000000000001".into(),
                index: 42,
            },
            flags: 16,
            mtu: 1543,
            ordinary: OrdinaryControl {
                interface: InterfaceId {
                    name: "lo".into(),
                    index: 1,
                },
                flags: 73,
                mtu: 65536,
            },
        }
    }
    fn measure(visible: bool) -> NativeMeasurement {
        let spec = spec();
        let mut entries = vec![
            spec.ordinary.interface.clone().into(),
            ObservedInterface {
                name: "tun0".into(),
                index: Some(9),
                ifaddrs: None,
            },
        ];
        if visible {
            entries.push(spec.interface.into());
        }
        NativeMeasurement {
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            flags: if visible {
                Sample::Value(spec.flags)
            } else {
                Sample::Error(ProbeError::Errno(19))
            },
            mtu: if visible {
                Sample::Value(spec.mtu)
            } else {
                Sample::Error(ProbeError::Errno(19))
            },
            ifaddrs: Sample::Value(entries.clone()),
            links: Sample::Value(entries),
            ordinary_flags: Sample::Value(73),
            ordinary_mtu: Sample::Value(65536),
        }
    }
    #[test]
    fn scoped_proof_requires_its_real_controls_and_preserves_unrelated_objects() {
        let (spec, absent, positive) = (spec(), measure(false), measure(true));
        assert!(
            matches!(evaluate_native_fixture(&spec, &absent, &positive, &absent, &positive, &absent), ScopedNativeResult::Proven { checks } if checks.len() == 4)
        );
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &absent, &absent, &absent, &absent),
            ScopedNativeResult::Unverified {
                observed_leaks: Vec::new(),
                reason: ControlFailure::MissingPositiveControl
            }
        );
        assert_eq!(
            evaluate_native_fixture(&spec, &positive, &positive, &absent, &positive, &absent),
            ScopedNativeResult::Unverified {
                observed_leaks: Vec::new(),
                reason: ControlFailure::MissingNegativeControl
            }
        );
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &absent, &positive, &positive),
            ScopedNativeResult::Unverified {
                observed_leaks: Vec::new(),
                reason: ControlFailure::CleanupUnconfirmed
            }
        );
    }
    #[test]
    fn leaks_permissions_fixture_changes_and_broken_ordinary_views_are_distinct() {
        let (spec, absent, positive) = (spec(), measure(false), measure(true));
        assert!(
            matches!(evaluate_native_fixture(&spec, &absent, &positive, &positive, &positive, &absent), ScopedNativeResult::Leaked { checks, .. } if checks.len() == 4)
        );
        let mut denied = absent.clone();
        denied.flags = Sample::Error(ProbeError::Errno(13));
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &denied, &positive, &absent),
            ScopedNativeResult::Proven {
                checks: vec![
                    NativeCheck::IoctlMtu,
                    NativeCheck::Getifaddrs,
                    NativeCheck::NetlinkGetlink
                ]
            }
        );
        let mut broken = absent.clone();
        broken.ordinary_mtu = Sample::Value(0);
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &broken, &positive, &absent),
            ScopedNativeResult::Proven {
                checks: vec![
                    NativeCheck::IoctlFlags,
                    NativeCheck::Getifaddrs,
                    NativeCheck::NetlinkGetlink
                ]
            }
        );
        let mut changed = positive.clone();
        changed.mtu = Sample::Value(1500);
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &absent, &changed, &absent),
            ScopedNativeResult::Unverified {
                observed_leaks: Vec::new(),
                reason: ControlFailure::FixtureChanged
            }
        );
    }

    #[test]
    fn confirmed_leaks_survive_later_probe_and_cleanup_failures() {
        let (spec, absent, positive) = (spec(), measure(false), measure(true));
        let mut partial = absent.clone();
        partial.flags = Sample::Value(16);
        partial.mtu = Sample::Error(ProbeError::Errno(13));
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &partial, &positive, &absent),
            ScopedNativeResult::Leaked {
                checks: vec![NativeCheck::IoctlFlags],
                incomplete: vec![ControlFailure::ProbeUnavailable]
            }
        );
        assert!(
            matches!(evaluate_native_fixture(&spec, &absent, &positive, &positive, &positive, &positive), ScopedNativeResult::Leaked { checks, incomplete } if checks.len() == 4 && incomplete == vec![ControlFailure::CleanupUnconfirmed])
        );
    }

    #[test]
    fn malformed_late_controls_cannot_erase_qualified_interface_leaks() {
        let (spec, absent, positive) = (spec(), measure(false), measure(true));
        for phase in [3, 4] {
            let mut phases = [
                absent.clone(),
                positive.clone(),
                positive.clone(),
                positive.clone(),
                absent.clone(),
            ];
            phases[phase].links = Sample::Value(vec![
                spec.ordinary.interface.clone().into(),
                spec.ordinary.interface.clone().into(),
            ]);
            assert!(!phases[phase].bounded());
            let result = evaluate_native_fixture(
                &spec, &phases[0], &phases[1], &phases[2], &phases[3], &phases[4],
            );
            assert_eq!(
                result,
                ScopedNativeResult::Unverified {
                    reason: ControlFailure::InvalidSpec,
                    observed_leaks: vec![
                        NativeCheck::IoctlFlags,
                        NativeCheck::IoctlMtu,
                        NativeCheck::Getifaddrs,
                        NativeCheck::NetlinkGetlink,
                    ],
                },
                "lost qualified leaks in phase {phase}"
            );
        }
    }

    #[test]
    fn malformed_identity_lists_and_unknown_indices_cannot_qualify_the_affected_check() {
        let (spec, absent, positive) = (spec(), measure(false), measure(true));
        for index in [0, u32::MAX] {
            let mut bad = absent.clone();
            if let Sample::Value(entries) = &mut bad.links {
                entries.push(ObservedInterface {
                    name: "eth0".into(),
                    index: Some(index),
                    ifaddrs: None,
                });
            }
            assert!(!bad.bounded());
            assert!(!matches!(
                evaluate_native_fixture(&spec, &absent, &positive, &bad, &positive, &absent),
                ScopedNativeResult::Proven { .. }
            ));
        }
        let mut duplicate = absent.clone();
        if let Sample::Value(entries) = &mut duplicate.links {
            entries.push(spec.ordinary.interface.clone().into());
        }
        assert!(!duplicate.bounded());
        let mut unknown = absent.clone();
        if let Sample::Value(entries) = &mut unknown.ifaddrs {
            entries.push(ObservedInterface {
                name: "eth0".into(),
                index: None,
                ifaddrs: None,
            });
        }
        assert_eq!(
            evaluate_native_fixture(&spec, &absent, &positive, &unknown, &positive, &absent),
            ScopedNativeResult::Proven {
                checks: vec![
                    NativeCheck::IoctlFlags,
                    NativeCheck::IoctlMtu,
                    NativeCheck::NetlinkGetlink
                ]
            }
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticThreadIdentity {
    pub uid: u32,
    pub pid: u32,
    pub process_start_ticks: u64,
    pub tid: u32,
    pub thread_start_ticks: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeWorkerRequest {
    pub session: u64,
    pub core_epoch: u64,
    pub tid: u32,
}

mod link_access;
pub use link_access::*;
mod native_pair;
mod native_twin;
mod path_access;
pub use native_pair::*;
pub use native_twin::{NativeTwinControl, evaluate_twin_native_fixture};
pub use path_access::AndroidPathDenials;
