//! Complete required contract and run identity. The implemented fixture is a
//! subset; absent stimulus/observations never remove a required check.
use serde::{Deserialize, Serialize};

use crate::{NativeFixtureSpec, NativeMeasurement, ScopedNativeResult};

pub const DIAGNOSTIC_CONTRACT: u32 = 17;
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
}
impl DiagnosticFingerprint {
    pub fn reusable(&self) -> bool {
        !self.boot_id.is_empty()
            && self.core_epoch != 0
            && digest(&self.policy_sha256)
            && digest(&self.runtime_sha256)
            && self.platform_sha256.as_deref().is_some_and(digest)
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

/// Optional context from the same app process that measured the Zygisk
/// surfaces. Absence on an old wire or before worker submission is distinct
/// from a worker which looked for a valid report and found none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZygiskHeartbeat {
    Missing,
    Reported {
        generation: Option<u64>,
        requested_hooks: u32,
        installed_hooks: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZygiskHookStatus {
    Missing,
    Failed,
    Partial,
    Installed,
}

impl ZygiskHeartbeat {
    pub fn status(self) -> ZygiskHookStatus {
        match self {
            Self::Missing => ZygiskHookStatus::Missing,
            Self::Reported {
                installed_hooks: 0, ..
            } => ZygiskHookStatus::Failed,
            Self::Reported {
                requested_hooks,
                installed_hooks,
                ..
            } if requested_hooks != installed_hooks => ZygiskHookStatus::Partial,
            Self::Reported { .. } => ZygiskHookStatus::Installed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerNativeReport {
    Measured {
        native: Box<NativeMeasurement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        twin: Option<Box<NativeMeasurement>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zygisk: Option<ZygiskHeartbeat>,
    },
    CoreOwned,
    NotRequired,
}
impl WorkerNativeReport {
    pub fn zygisk(&self) -> Option<ZygiskHeartbeat> {
        match self {
            Self::Measured { zygisk, .. } => *zygisk,
            Self::CoreOwned | Self::NotRequired => None,
        }
    }

    pub fn measurement(&self) -> Option<&NativeMeasurement> {
        match self {
            Self::Measured { native, .. } => Some(native),
            Self::CoreOwned | Self::NotRequired => None,
        }
    }

    pub fn twin(&self) -> Option<&NativeMeasurement> {
        match self {
            Self::Measured { twin, .. } => twin.as_deref(),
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
    /// Older workers can still report exposures without the additional read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_twin: bool,
    pub framework: bool,
    pub fixture: Option<NativeFixtureSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routes: Option<crate::RouteFixtureSpec>,
}
impl DiagnosticWorkerTask {
    pub fn interface_name(&self) -> String {
        self.fixture.as_ref().map_or_else(
            || NativeFixtureSpec::generated_name(self.session, false),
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
    pub zygisk: Option<ZygiskHeartbeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel_filters: Option<crate::KernelFilterResult>,
    /// Core-admitted Android collector for the paired readings. Each check
    /// still needs its own observations of the ordinary control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_twin: Option<crate::DiagnosticThreadIdentity>,
    #[serde(default, skip_serializing_if = "crate::AndroidPathDenials::is_empty")]
    pub android_paths: crate::AndroidPathDenials,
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
    fn rpc53_workers_can_omit_the_twin_and_old_readers_still_receive_the_primary() {
        let task: DiagnosticWorkerTask = serde_json::from_str(
            r#"{"session":7,"core_epoch":9,"native_collector":"android_worker","framework":true,"fixture":null}"#,
        ).unwrap();
        assert!(!task.read_twin);
        assert!(
            serde_json::to_value(&task)
                .unwrap()
                .get("read_twin")
                .is_none()
        );
        let primary = NativeMeasurement::unavailable(crate::ProbeError::Timeout);
        let old_report = serde_json::json!({"measured":{"native":primary}});
        let report: WorkerNativeReport = serde_json::from_value(old_report.clone()).unwrap();
        assert_eq!(report.measurement(), Some(&primary));
        assert!(report.twin().is_none());
        assert!(report.zygisk().is_none());
        assert_eq!(serde_json::to_value(report).unwrap(), old_report);

        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum PreviousReport {
            Measured { native: Box<NativeMeasurement> },
        }
        let pair = WorkerNativeReport::Measured {
            zygisk: Some(ZygiskHeartbeat::Missing),
            native: Box::new(primary.clone()),
            twin: Some(Box::new(NativeMeasurement::unavailable(
                crate::ProbeError::Unsupported,
            ))),
        };
        let wire = serde_json::to_vec(&pair).unwrap();
        let PreviousReport::Measured { native } = serde_json::from_slice(&wire).unwrap();
        assert_eq!(*native, primary);
        assert_eq!(
            serde_json::from_slice::<WorkerNativeReport>(&wire).unwrap(),
            pair
        );
    }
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
            session: 1,
            framework: None,
            fingerprint: DiagnosticFingerprint {
                boot_id: "boot".into(),
                core_epoch: 9,
                policy_sha256: "a".repeat(64),
                runtime_sha256: "b".repeat(64),
                platform_sha256: None,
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
