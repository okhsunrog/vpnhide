//! Complete required contract and run identity. The implemented fixture is a
//! subset; absent stimulus/observations never remove a required check.
use serde::{Deserialize, Serialize};

use crate::{NativeFixtureSpec, NativeMeasurement, ScopedNativeResult};

pub const DIAGNOSTIC_CONTRACT: u32 = 15;
pub const DIAGNOSTIC_MTU: u32 = 1543;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredCheck {
    IoctlFlags,
    IoctlMtu,
    Getifaddrs,
    NetlinkLinks,
    IoctlAddresses,
    BindToDevice,
    NetlinkAddresses,
    NetlinkRoutes,
    NetlinkRules,
    ProcRoutes,
    ProcInterfaces,
    SysInterfaces,
    FrameworkNetworks,
    FrameworkDefaultNetwork,
    FrameworkCapabilities,
    FrameworkLinkProperties,
    FrameworkLegacyInfo,
    FrameworkCallbacks,
    FrameworkPendingIntent,
    PackageVisibility,
    Ports,
    Filesystem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticPlan {
    pub contract: u32,
    pub context: crate::DiagnosticContext,
    pub required: Vec<RequiredCheck>,
}
impl DiagnosticPlan {
    /// Conservative context for callers without provider/platform observations.
    /// Unknown inputs cannot drop expected hooks.
    pub fn supported(filesystem: bool) -> Self {
        Self::for_context(crate::DiagnosticContext {
            filesystem,
            ..Default::default()
        })
    }
    pub fn for_context(context: crate::DiagnosticContext) -> Self {
        Self {
            contract: DIAGNOSTIC_CONTRACT,
            context,
            required: context.required(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticFingerprint {
    pub boot_id: String,
    pub core_epoch: u64,
    pub policy_sha256: String,
    /// Selection, delivery and loaded runtime identity; never a module path.
    pub runtime_sha256: String,
    /// Build + Connectivity APEX identity. Missing evidence disables reuse.
    pub platform_sha256: Option<String>,
    /// Live non-worker process identities and the generations actually read.
    /// Unknown is distinct from an observed empty process set.
    pub loaded_generations_sha256: Option<String>,
    pub loaded_generations_complete: bool,
}
impl DiagnosticFingerprint {
    pub fn reusable(&self) -> bool {
        !self.boot_id.is_empty()
            && self.core_epoch != 0
            && digest(&self.policy_sha256)
            && digest(&self.runtime_sha256)
            && self.loaded_generations_complete
            && self.platform_sha256.as_deref().is_some_and(digest)
            && self
                .loaded_generations_sha256
                .as_deref()
                .is_some_and(digest)
    }
}
fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Native observations have exactly one owner per run. Java and Ports always
/// remain in the genuine Android worker, independently of this assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeCollector {
    AndroidWorker,
    CoreWorker,
    NotRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerNativeReport {
    Measured { native: Box<NativeMeasurement> },
    CoreOwned,
    NotRequired,
}
impl WorkerNativeReport {
    pub fn measurement(&self) -> Option<&NativeMeasurement> {
        match self {
            Self::Measured { native } => Some(native),
            Self::CoreOwned | Self::NotRequired => None,
        }
    }

    pub fn collector(&self) -> NativeCollector {
        match self {
            Self::Measured { .. } => NativeCollector::AndroidWorker,
            Self::CoreOwned => NativeCollector::CoreWorker,
            Self::NotRequired => NativeCollector::NotRequired,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticWorkerTask {
    pub session: u64,
    pub core_epoch: u64,
    pub native_collector: NativeCollector,
    pub framework: bool,
    pub fixture: Option<NativeFixtureSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<crate::RouteFixtureSpec>,
}
impl DiagnosticWorkerTask {
    pub fn interface_name(&self) -> String {
        self.fixture.as_ref().map_or_else(
            || format!("tun{:012x}", self.session & 0xffff_ffff_ffff),
            |fixture| fixture.interface.name.clone(),
        )
    }
    pub fn mtu(&self) -> u32 {
        self.fixture
            .as_ref()
            .map_or(DIAGNOSTIC_MTU, |fixture| fixture.mtu)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticWorkerReport {
    pub session: u64,
    pub core_epoch: u64,
    pub native: WorkerNativeReport,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticError {
    Disabled,
    Busy,
    WrongProcess,
    Expired,
    StaleSession,
    Malformed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStage {
    Coordinator,
    NativeFixture,
    WorkerStart,
    NativeMeasurement,
    FrameworkAndPorts,
    Cleanup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticFailureKind {
    Timeout,
    Busy,
    Cancelled,
    Unavailable,
    CleanupUnconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticFailure {
    pub stage: DiagnosticStage,
    pub kind: DiagnosticFailureKind,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DiagnosticOutcome {
    Running,
    /// Execution finished. The per-check assessment determines the verdict.
    Finished {
        native: Option<ScopedNativeResult>,
    },
    Infrastructure {
        failure: DiagnosticFailure,
        native: Option<ScopedNativeResult>,
        cleanup_confirmed: Option<bool>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_filters: Option<crate::KernelFilterResult>,
    /// Both readers observed EPERM on VPN, twin and loopback with unbound
    /// socket readback. Older runs contain no evidence of a platform denial.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bind_request_denied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_request_denial: Option<crate::LinkRequestDenial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<crate::ScopedPortsResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<crate::ScopedRouteResult>,
    #[serde(default)]
    pub filesystem: Option<crate::ScopedFilesystemResult>,
    #[serde(default)]
    pub sys_interfaces: Option<crate::ScopedSysInterfaceResult>,
    #[serde(default)]
    pub proc_interfaces: Option<crate::ScopedProcInterfaceResult>,
    #[serde(default)]
    pub addresses: Option<crate::ScopedAddressResult>,
    #[serde(default)]
    pub binding: Option<crate::ScopedBindResult>,
    pub session: u64,
    pub fingerprint: DiagnosticFingerprint,
    pub plan: DiagnosticPlan,
    pub outcome: DiagnosticOutcome,
    pub framework: Option<crate::framework::ScopedFrameworkResult>,
    pub stale: bool,
}
impl DiagnosticRun {
    pub fn record_ports(&mut self, ports: crate::ScopedPortsResult) {
        self.ports = Some(ports);
    }

    pub fn record_routes(&mut self, routes: crate::ScopedRouteResult) {
        self.routes = Some(routes);
    }

    pub fn record_filesystem(&mut self, result: crate::ScopedFilesystemResult) {
        self.filesystem = Some(result);
    }
    pub fn record_sys_interfaces(&mut self, result: crate::ScopedSysInterfaceResult) {
        self.sys_interfaces = Some(result);
    }
    pub fn record_addresses(&mut self, addresses: crate::ScopedAddressResult) {
        self.addresses = Some(addresses);
    }
    pub fn record_proc_interfaces(&mut self, result: crate::ScopedProcInterfaceResult) {
        self.proc_interfaces = Some(result);
    }
    pub fn record_binding(&mut self, binding: crate::ScopedBindResult) {
        self.binding = Some(binding);
    }
    pub fn record_framework(&mut self, framework: crate::framework::ScopedFrameworkResult) {
        self.framework = Some(framework);
    }
    pub fn record_native(&mut self, native: ScopedNativeResult) {
        self.outcome = DiagnosticOutcome::Finished {
            native: Some(native),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NativeCheck;
    #[test]
    fn optional_filesystem_plan_depends_on_desired_feature_not_available_stimuli() {
        use RequiredCheck::*;
        let plain = DiagnosticPlan::supported(false);
        let filesystem = DiagnosticPlan::supported(true);
        assert_eq!(plain.required.len(), 20);
        assert!(!plain.required.contains(&SysInterfaces));
        assert!(!plain.required.contains(&Filesystem));
        assert!(filesystem.required.contains(&SysInterfaces));
        assert!(filesystem.required.contains(&Filesystem));
        for check in [
            NetlinkRoutes,
            NetlinkRules,
            ProcRoutes,
            ProcInterfaces,
            FrameworkCallbacks,
            FrameworkPendingIntent,
            PackageVisibility,
            Ports,
        ] {
            assert!(plain.required.contains(&check));
        }
        let mut base = filesystem.required;
        base.retain(|c| !matches!(c, SysInterfaces | Filesystem));
        assert_eq!(base, plain.required);
    }
    #[test]
    fn four_native_successes_never_replace_the_supported_contract() {
        let mut run = DiagnosticRun {
            kernel_filters: Some(crate::assessment::tests::twin_evidence()),
            bind_request_denied: false,
            link_request_denial: None,
            ports: None,
            routes: None,
            filesystem: None,
            sys_interfaces: None,
            proc_interfaces: None,
            addresses: None,
            binding: None,
            session: 1,
            framework: None,
            fingerprint: DiagnosticFingerprint {
                boot_id: "boot".into(),
                core_epoch: 9,
                policy_sha256: "a".repeat(64),
                runtime_sha256: "b".repeat(64),
                platform_sha256: None,
                loaded_generations_sha256: None,
                loaded_generations_complete: false,
            },
            plan: crate::assessment::tests::kernel_plan(true),
            outcome: DiagnosticOutcome::Running,
            stale: false,
        };
        assert!(!run.fingerprint.reusable());
        run.record_native(ScopedNativeResult::Proven {
            checks: vec![
                NativeCheck::IoctlFlags,
                NativeCheck::IoctlMtu,
                NativeCheck::Getifaddrs,
                NativeCheck::NetlinkGetlink,
            ],
        });
        let missing: Vec<_> = run
            .assessment()
            .checks
            .into_iter()
            .filter_map(|row| {
                (!matches!(row.outcome, crate::CheckOutcome::Proven)).then_some(row.check)
            })
            .collect();
        assert_eq!(missing.len(), 19);
        assert!(missing.contains(&RequiredCheck::Getifaddrs));
        assert!(missing.contains(&RequiredCheck::FrameworkCallbacks));
        assert!(missing.contains(&RequiredCheck::BindToDevice));
        assert!(missing.contains(&RequiredCheck::Filesystem));
    }
}
