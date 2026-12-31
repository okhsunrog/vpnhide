//! Typed framework observations only. All admission, authority and verdicts are Core-owned.
use crate::{CoreDiagnosticError, CoreDiagnosticWorkerTask, CoreProbeError, CoreSession};
use vpnhide_diagnostic_model::framework_callbacks::{
    CallbackEvent, CallbackObservation, CallbackRegistration,
};
use vpnhide_diagnostic_model::framework_packages::{PackageObservation, PackageQuery};
use vpnhide_diagnostic_model::framework_pending::{PendingObservation, PendingRegistration};
use vpnhide_diagnostic_model::{Sample, framework as model};
macro_rules! sample {
    ($name:ident, $ty:ty) => {
        #[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
        pub enum $name {
            Value { value: $ty },
            Error { error: CoreProbeError },
        }
        impl From<Sample<$ty>> for $name {
            fn from(value: Sample<$ty>) -> Self {
                match value {
                    Sample::Value(value) => Self::Value { value },
                    Sample::Error(error) => Self::Error {
                        error: error.into(),
                    },
                }
            }
        }
        impl From<$name> for Sample<$ty> {
            fn from(value: $name) -> Self {
                match value {
                    $name::Value { value } => Self::Value(value),
                    $name::Error { error } => Self::Error(error.into()),
                }
            }
        }
    };
}
sample!(CoreBooleanSample, bool);
sample!(CoreHandlesSample, Vec<u64>);
sample!(CoreTextSample, String);
sample!(CoreOptionalHandleSample, Option<u64>);
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CoreCapabilityFields {
    pub vpn_transport: bool,
    pub wifi_transport: bool,
    pub not_vpn: bool,
    pub vpn_transport_info: bool,
}
impl From<CoreCapabilityFields> for model::CapabilityFields {
    fn from(v: CoreCapabilityFields) -> Self {
        Self {
            vpn_transport: v.vpn_transport,
            wifi_transport: v.wifi_transport,
            not_vpn: v.not_vpn,
            vpn_transport_info: v.vpn_transport_info,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreLinkFields {
    pub interface_name: Option<String>,
    pub vpn_route: bool,
    pub ordinary_route: bool,
}
impl From<CoreLinkFields> for model::LinkFields {
    fn from(v: CoreLinkFields) -> Self {
        Self {
            interface_name: v.interface_name,
            vpn_route: v.vpn_route,
            ordinary_route: v.ordinary_route,
        }
    }
}

macro_rules! optional_sample {
    ($name:ident,$fields:ty,$target:ty) => {
        #[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
        pub enum $name {
            Value { value: Option<$fields> },
            Error { error: CoreProbeError },
        }
        impl From<$name> for Sample<Option<$target>> {
            fn from(v: $name) -> Self {
                match v {
                    $name::Value { value } => Self::Value(value.map(Into::into)),
                    $name::Error { error } => Self::Error(error.into()),
                }
            }
        }
    };
}
optional_sample!(
    CoreCapabilitySample,
    CoreCapabilityFields,
    model::CapabilityFields
);
optional_sample!(CoreLinkSample, CoreLinkFields, model::LinkFields);
optional_sample!(
    CoreLegacyInfoSample,
    CoreLegacyNetworkInfo,
    vpnhide_diagnostic_model::framework_legacy::LegacyNetworkInfo
);

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreLegacyCallWindow {
    pub started_boot_ns: u64,
    pub finished_boot_ns: u64,
}
impl From<CoreLegacyCallWindow> for vpnhide_diagnostic_model::framework_legacy::LegacyCallWindow {
    fn from(v: CoreLegacyCallWindow) -> Self {
        Self {
            started_boot_ns: v.started_boot_ns,
            finished_boot_ns: v.finished_boot_ns,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreLegacyNetworkInfo {
    pub network_type: i32,
    pub state: String,
    pub detailed_state: String,
    pub fixture: bool,
}
impl From<CoreLegacyNetworkInfo> for vpnhide_diagnostic_model::framework_legacy::LegacyNetworkInfo {
    fn from(v: CoreLegacyNetworkInfo) -> Self {
        Self {
            network_type: v.network_type,
            state: v.state,
            detailed_state: v.detailed_state,
            fixture: v.fixture,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreLegacyOrdinary {
    pub count: u32,
    pub sha256: String,
    pub fixture_present: bool,
}
impl From<CoreLegacyOrdinary> for vpnhide_diagnostic_model::framework_legacy::LegacyOrdinary {
    fn from(v: CoreLegacyOrdinary) -> Self {
        Self {
            count: v.count,
            sha256: v.sha256,
            fixture_present: v.fixture_present,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreLegacyInfosSample {
    Value { value: Vec<CoreLegacyNetworkInfo> },
    Error { error: CoreProbeError },
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreLegacyOrdinarySample {
    Value { value: CoreLegacyOrdinary },
    Error { error: CoreProbeError },
}
impl From<CoreLegacyInfosSample>
    for Sample<Vec<vpnhide_diagnostic_model::framework_legacy::LegacyNetworkInfo>>
{
    fn from(v: CoreLegacyInfosSample) -> Self {
        match v {
            CoreLegacyInfosSample::Value { value } => {
                Self::Value(value.into_iter().map(Into::into).collect())
            }
            CoreLegacyInfosSample::Error { error } => Self::Error(error.into()),
        }
    }
}
impl From<CoreLegacyOrdinarySample>
    for Sample<vpnhide_diagnostic_model::framework_legacy::LegacyOrdinary>
{
    fn from(v: CoreLegacyOrdinarySample) -> Self {
        match v {
            CoreLegacyOrdinarySample::Value { value } => Self::Value(value.into()),
            CoreLegacyOrdinarySample::Error { error } => Self::Error(error.into()),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreFrameworkObservation {
    pub networks: CoreHandlesSample,
    pub network_for_type: CoreOptionalHandleSample,
    pub vpn_capabilities: CoreCapabilitySample,
    pub vpn_properties: CoreLinkSample,
    pub ordinary_capabilities: CoreCapabilitySample,
    pub ordinary_properties: CoreLinkSample,
    pub ordinary_capabilities_sha256: CoreTextSample,
    pub ordinary_properties_sha256: CoreTextSample,
    pub active_network: CoreActiveNetworkObservation,
    pub legacy_type_window: Option<CoreLegacyCallWindow>,
    pub legacy_enumeration_window: Option<CoreLegacyCallWindow>,
    pub legacy_type: CoreLegacyInfoSample,
    pub legacy_enumeration: CoreLegacyInfosSample,
    pub legacy_ordinary: CoreLegacyOrdinarySample,
    pub callbacks: Vec<CoreCallbackObservation>,
    pub pending_intents: Vec<CorePendingObservation>,
    pub package_visibility: Vec<CorePackageObservation>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CorePackageQuery {
    PackageInfo,
    ApplicationInfo,
    InstalledPackages,
    InstalledApplications,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CorePackageObservation {
    pub query: CorePackageQuery,
    pub target_present: bool,
    pub ordinary_present: bool,
    pub remaining_sha256: Option<String>,
}
impl From<CorePackageObservation> for PackageObservation {
    fn from(value: CorePackageObservation) -> Self {
        Self {
            query: match value.query {
                CorePackageQuery::PackageInfo => PackageQuery::PackageInfo,
                CorePackageQuery::ApplicationInfo => PackageQuery::ApplicationInfo,
                CorePackageQuery::InstalledPackages => PackageQuery::InstalledPackages,
                CorePackageQuery::InstalledApplications => PackageQuery::InstalledApplications,
            },
            target_present: value.target_present,
            ordinary_present: value.ordinary_present,
            remaining_sha256: value.remaining_sha256,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CorePendingRegistration {
    Listen,
    Request,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CorePendingObservation {
    pub registration: CorePendingRegistration,
    pub handles: Vec<u64>,
    pub malformed: bool,
}
impl From<CorePendingObservation> for PendingObservation {
    fn from(value: CorePendingObservation) -> Self {
        Self {
            registration: match value.registration {
                CorePendingRegistration::Listen => PendingRegistration::Listen,
                CorePendingRegistration::Request => PendingRegistration::Request,
            },
            handles: value.handles,
            malformed: value.malformed,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreCallbackRegistration {
    Listen,
    Default,
    Request,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreCallbackEvent {
    Available {
        handle: u64,
    },
    Lost {
        handle: u64,
    },
    Capabilities {
        handle: u64,
        value: CoreCapabilityFields,
    },
    Properties {
        handle: u64,
        value: CoreLinkFields,
    },
}
impl From<CoreCallbackEvent> for CallbackEvent {
    fn from(event: CoreCallbackEvent) -> Self {
        match event {
            CoreCallbackEvent::Available { handle } => Self::Available { handle },
            CoreCallbackEvent::Lost { handle } => Self::Lost { handle },
            CoreCallbackEvent::Capabilities { handle, value } => Self::Capabilities {
                handle,
                value: value.into(),
            },
            CoreCallbackEvent::Properties { handle, value } => Self::Properties {
                handle,
                value: value.into(),
            },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreCallbackObservation {
    pub registration: CoreCallbackRegistration,
    pub events: Vec<CoreCallbackEvent>,
}
impl From<CoreCallbackObservation> for CallbackObservation {
    fn from(value: CoreCallbackObservation) -> Self {
        Self {
            registration: match value.registration {
                CoreCallbackRegistration::Listen => CallbackRegistration::Listen,
                CoreCallbackRegistration::Default => CallbackRegistration::Default,
                CoreCallbackRegistration::Request => CallbackRegistration::Request,
            },
            events: value.events.into_iter().map(Into::into).collect(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreActiveNetworkObservation {
    pub window: Option<CoreLegacyCallWindow>,
    pub handle: CoreOptionalHandleSample,
    pub capabilities: CoreCapabilitySample,
    pub info: CoreLegacyInfoSample,
}
impl From<CoreFrameworkObservation> for model::FrameworkObservation {
    fn from(v: CoreFrameworkObservation) -> Self {
        Self {
            networks: v.networks.into(),
            network_for_type: v.network_for_type.into(),
            vpn_capabilities: v.vpn_capabilities.into(),
            vpn_properties: v.vpn_properties.into(),
            ordinary_capabilities: v.ordinary_capabilities.into(),
            ordinary_properties: v.ordinary_properties.into(),
            ordinary_capabilities_sha256: v.ordinary_capabilities_sha256.into(),
            ordinary_properties_sha256: v.ordinary_properties_sha256.into(),
            callbacks: v.callbacks.into_iter().map(Into::into).collect(),
            pending_intents: v.pending_intents.into_iter().map(Into::into).collect(),
            package_visibility: v.package_visibility.into_iter().map(Into::into).collect(),
            active_network: vpnhide_diagnostic_model::framework_default::ActiveNetworkObservation {
                window: v.active_network.window.map(Into::into),
                handle: v.active_network.handle.into(),
                capabilities: v.active_network.capabilities.into(),
                info: v.active_network.info.into(),
            },
            legacy: vpnhide_diagnostic_model::framework_legacy::LegacyObservation {
                type_window: v.legacy_type_window.map(Into::into),
                enumeration_window: v.legacy_enumeration_window.map(Into::into),
                type_info: v.legacy_type.into(),
                enumeration: v.legacy_enumeration.into(),
                ordinary: v.legacy_ordinary.into(),
            },
        }
    }
}
macro_rules! simple_enum {
    ($name:ident, $source:ident, $($variant:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
        pub enum $name { $($variant),+ }
        impl From<model::$source> for $name { fn from(v: model::$source) -> Self { match v { $(model::$source::$variant => Self::$variant),+ } } }
        impl From<$name> for model::$source { fn from(v: $name) -> Self { match v { $($name::$variant => Self::$variant),+ } } }
    }
}
simple_enum!(
    CoreFrameworkPhase,
    FrameworkWorkerPhase,
    Prepared,
    Raw,
    Protected,
    Revoked,
    Finished
);
simple_enum!(
    CoreFrameworkCheck,
    FrameworkCheck,
    Networks,
    Capabilities,
    LinkProperties,
    LegacyTypeVpn,
    LegacyEnumeration,
    DefaultNetwork,
    Callbacks,
    PendingIntent,
    PackageVisibility
);
simple_enum!(
    CoreFrameworkControlFailure,
    FrameworkControlFailure,
    InvalidEnvelope,
    IdentityChanged,
    MissingNegativeControl,
    MissingPositiveControl,
    SourceChanged,
    ProductionPathNotObserved,
    OrdinaryObjectsChanged,
    MissingRouteControl,
    MissingCapabilityControl,
    MissingTransportInfoControl,
    NetworkForTypeUnavailable,
    ActiveNetworkMismatch,
    CallbackMismatch,
    ProbeUnavailable,
    CleanupUnconfirmed
);
simple_enum!(
    CoreFrameworkEvidencePhase,
    FrameworkPhase,
    Prepared,
    Raw,
    Protected,
    Revoked
);

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreFrameworkFailureScope {
    Run,
    Check { check: CoreFrameworkCheck },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreFrameworkFailure {
    pub scope: CoreFrameworkFailureScope,
    pub phase: Option<CoreFrameworkEvidencePhase>,
    pub reason: CoreFrameworkControlFailure,
}

impl From<model::FrameworkFailure> for CoreFrameworkFailure {
    fn from(v: model::FrameworkFailure) -> Self {
        Self {
            scope: match v.scope {
                model::FrameworkFailureScope::Run => CoreFrameworkFailureScope::Run,
                model::FrameworkFailureScope::Check(check) => CoreFrameworkFailureScope::Check {
                    check: check.into(),
                },
            },
            phase: v.phase.map(Into::into),
            reason: v.reason.into(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreFrameworkTask {
    pub phase: CoreFrameworkPhase,
    pub vpn_handle: u64,
    pub ordinary_handle: u64,
    pub vpn_marker: String,
    pub ordinary_marker: String,
    pub package_visibility: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreFrameworkAttribution {
    pub session: u64,
    pub core_epoch: u64,
    pub boot_id: String,
    pub worker_uid: u32,
    pub worker_pid: u32,
    pub worker_start_ticks: u64,
    pub system_server_pid: u32,
    pub system_server_start_ticks: u64,
    pub hook_source_sha256: String,
    pub source_profile_sha256: String,
}
impl From<model::FrameworkAttribution> for CoreFrameworkAttribution {
    fn from(v: model::FrameworkAttribution) -> Self {
        Self {
            session: v.session,
            core_epoch: v.core_epoch,
            boot_id: v.boot_id,
            worker_uid: v.worker_uid,
            worker_pid: v.worker_pid,
            worker_start_ticks: v.worker_start_ticks,
            system_server_pid: v.system_server_pid,
            system_server_start_ticks: v.system_server_start_ticks,
            hook_source_sha256: v.hook_source_sha256,
            source_profile_sha256: v.source_profile_sha256,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreScopedFrameworkResult {
    pub attribution: Option<CoreFrameworkAttribution>,
    pub proven: Vec<CoreFrameworkCheck>,
    pub leaked: Vec<CoreFrameworkCheck>,
    pub controls: Vec<CoreFrameworkControlFailure>,
}
impl From<model::ScopedFrameworkResult> for CoreScopedFrameworkResult {
    fn from(v: model::ScopedFrameworkResult) -> Self {
        let controls = v.controls();
        Self {
            attribution: v.attribution.map(Into::into),
            proven: v.proven.into_iter().map(Into::into).collect(),
            leaked: v.leaked.into_iter().map(Into::into).collect(),
            controls: controls.into_iter().map(Into::into).collect(),
        }
    }
}
#[uniffi::export(async_runtime = "tokio")]
impl CoreSession {
    pub async fn framework_worker_step(
        &self,
        task: CoreDiagnosticWorkerTask,
        hook_sha256: String,
        phase: CoreFrameworkPhase,
        previous: Option<CoreFrameworkObservation>,
    ) -> Result<Option<CoreFrameworkTask>, CoreDiagnosticError> {
        self.client
            .framework_worker_step(model::FrameworkWorkerRequest {
                session: task.session,
                core_epoch: task.core_epoch,
                hook_sha256,
                phase: phase.into(),
                previous: previous.map(Into::into),
            })
            .await?
            .map(|v| {
                v.map(|v| CoreFrameworkTask {
                    phase: v.phase.into(),
                    vpn_handle: v.vpn_handle,
                    ordinary_handle: v.ordinary_handle,
                    vpn_marker: v.vpn_marker,
                    ordinary_marker: v.ordinary_marker,
                    package_visibility: v.package_visibility,
                })
            })
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_worker_samples_keep_null_distinct_from_error_and_preserve_bounds() {
        let value = CoreFrameworkObservation {
            callbacks: vec![],
            pending_intents: vec![],
            package_visibility: vec![],
            active_network: CoreActiveNetworkObservation {
                window: None,
                handle: CoreOptionalHandleSample::Value { value: None },
                info: CoreLegacyInfoSample::Value { value: None },
                capabilities: CoreCapabilitySample::Error {
                    error: CoreProbeError::Unsupported,
                },
            },
            legacy_type_window: None,
            legacy_enumeration_window: None,
            legacy_type: CoreLegacyInfoSample::Value { value: None },
            legacy_enumeration: CoreLegacyInfosSample::Error {
                error: CoreProbeError::Unsupported,
            },
            legacy_ordinary: CoreLegacyOrdinarySample::Error {
                error: CoreProbeError::Unsupported,
            },
            networks: CoreHandlesSample::Value {
                value: (1..=257).collect(),
            },
            network_for_type: CoreOptionalHandleSample::Value { value: Some(42) },
            vpn_capabilities: CoreCapabilitySample::Error {
                error: CoreProbeError::Errno { code: 13 },
            },
            vpn_properties: CoreLinkSample::Value { value: None },
            ordinary_capabilities: CoreCapabilitySample::Value {
                value: Some(CoreCapabilityFields {
                    vpn_transport: false,
                    wifi_transport: true,
                    not_vpn: true,
                    vpn_transport_info: true,
                }),
            },
            ordinary_properties: CoreLinkSample::Value {
                value: Some(CoreLinkFields {
                    interface_name: Some("ipsec1".into()),
                    vpn_route: false,
                    ordinary_route: true,
                }),
            },
            ordinary_capabilities_sha256: CoreTextSample::Error {
                error: CoreProbeError::Unsupported,
            },
            ordinary_properties_sha256: CoreTextSample::Value {
                value: "a".repeat(64),
            },
        };
        let mapped: model::FrameworkObservation = value.into();
        assert_eq!(mapped.active_network.info, Sample::Value(None));
        assert_eq!(mapped.network_for_type, Sample::Value(Some(42)));
        assert!(
            mapped
                .ordinary_capabilities
                .value()
                .unwrap()
                .unwrap()
                .vpn_transport_info
        );
        assert!(!mapped.bounded());
        assert_eq!(mapped.vpn_properties, Sample::Value(None));
        assert!(
            mapped
                .ordinary_capabilities
                .value()
                .unwrap()
                .unwrap()
                .not_vpn
        );
        assert!(
            mapped
                .ordinary_properties
                .value()
                .unwrap()
                .as_ref()
                .unwrap()
                .ordinary_route
        );
        assert_eq!(
            mapped.vpn_capabilities,
            Sample::Error(vpnhide_diagnostic_model::ProbeError::Errno(13))
        );
        assert_eq!(
            mapped.ordinary_capabilities_sha256,
            Sample::Error(vpnhide_diagnostic_model::ProbeError::Unsupported)
        );
    }
}
