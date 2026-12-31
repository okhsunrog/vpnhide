//! Scoped framework fixture protocol. Source objects are deliberately dirty in
//! both phases; only the production hiding path may change protected observations.
use crate::{
    ProbeError, Sample,
    framework_callbacks::{CallbackObservation, CallbackSource},
    framework_default::{ActiveNetworkObservation, ActiveNetworkSource},
    framework_legacy::{LegacyObservation, LegacySourceEvidence},
    framework_packages::{PACKAGE_VISIBILITY_TARGET, PackageObservation, PackageSource},
    framework_pending::{PendingObservation, PendingSource},
};
use serde::{Deserialize, Serialize};
pub const FRAMEWORK_PROTOCOL: u32 = 8;
pub const FRAMEWORK_LEASE_MS: u64 = 25_000;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkPhase {
    Prepared,
    Raw,
    Protected,
    Revoked,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkFixtureSpec {
    pub vpn_net_id: u32,
    pub ordinary_net_id: u32,
    pub interface_name: String,
    pub mtu: u32,
    pub ordinary_interface_name: String,
    pub ordinary_mtu: u32,
    /// Android 12 introduced the platform VpnTransportInfo parcelable.
    pub vpn_transport_info: bool,
    pub package_visibility: Option<String>,
}
impl FrameworkFixtureSpec {
    pub fn valid(&self) -> bool {
        // These are invocation-local synthetic handles, never global netd IDs.
        self.vpn_net_id > 65_535
            && self.vpn_net_id <= i32::MAX as u32
            && self.ordinary_net_id > 65_535
            && self.ordinary_net_id <= i32::MAX as u32
            && self.vpn_net_id != self.ordinary_net_id
            && self.interface_name.len() == 15
            && self.interface_name.starts_with("tun")
            && self.interface_name[3..]
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && (1..=65_535).contains(&self.mtu)
            && self.ordinary_interface_name.starts_with("ipsec")
            && self.ordinary_interface_name.len() <= 15
            && self
                .ordinary_interface_name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric())
            && (1..=65_535).contains(&self.ordinary_mtu)
            && self
                .package_visibility
                .as_deref()
                .is_none_or(|name| name == PACKAGE_VISIBILITY_TARGET)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkEnvelope {
    pub version: u32,
    pub session: u64,
    pub core_epoch: u64,
    pub boot_id: String,
    pub nonce: String,
    pub expected_hook_sha256: String,
    pub worker_uid: u32,
    pub worker_pid: u32,
    pub worker_start_ticks: u64,
    pub expires_boot_ms: u64,
    pub generation: u32,
    pub phase: FrameworkPhase,
    pub fixture: FrameworkFixtureSpec,
}
impl FrameworkEnvelope {
    pub fn valid(&self) -> bool {
        self.version == FRAMEWORK_PROTOCOL
            && self.session > 0
            && self.session <= i64::MAX as u64
            && self.core_epoch > 0
            && self.core_epoch <= i64::MAX as u64
            && self.boot_id.len() == 36
            && self.boot_id.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
                }
            })
            && self.nonce.len() == 64
            && self
                .nonce
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.expected_hook_sha256.len() == 64
            && self
                .expected_hook_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.worker_uid >= 10_000
            && self.worker_uid <= i32::MAX as u32
            && self.worker_pid > 1
            && self.worker_pid <= i32::MAX as u32
            && self.worker_start_ticks > 0
            && self.expires_boot_ms > 0
            && self.expires_boot_ms <= i64::MAX as u64
            && self.generation
                == match self.phase {
                    FrameworkPhase::Prepared => 0,
                    FrameworkPhase::Raw => 1,
                    FrameworkPhase::Protected => 2,
                    FrameworkPhase::Revoked => 3,
                }
            && self.fixture.valid()
    }
    pub fn permits(&self, boot: &str, uid: u32, pid: u32, start: u64, now: u64) -> bool {
        self.valid()
            && self.boot_id == boot
            && self.worker_uid == uid
            && self.worker_pid == pid
            && self.worker_start_ticks == start
            && now < self.expires_boot_ms
            && self.expires_boot_ms - now <= FRAMEWORK_LEASE_MS
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkSourceIdentity {
    /// Public Network.getNetworkHandle() from actual constructed Android objects.
    /// Core treats these as opaque and never guesses Android's handle encoding.
    pub vpn_handle: u64,
    pub ordinary_handle: u64,
    pub profile_sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkAcknowledgement {
    pub version: u32,
    pub session: u64,
    pub core_epoch: u64,
    pub nonce: String,
    pub generation: u32,
    pub phase: FrameworkPhase,
    pub worker_uid: u32,
    pub worker_pid: u32,
    pub worker_start_ticks: u64,
    pub sources: FrameworkSourceIdentity,
    pub fixture: FrameworkFixtureSpec,
    pub system_server_pid: u32,
    pub system_server_start_ticks: u64,
    pub hook_sha256: String,
    pub networks_source: bool,
    pub network_for_type_source: bool,
    pub capabilities_source: bool,
    pub properties_source: bool,
    pub networks_filtered: bool,
    pub capabilities_filtered: bool,
    pub properties_filtered: bool,
    pub active_network: ActiveNetworkSource,
    pub callbacks: Vec<CallbackSource>,
    pub pending_intents: Vec<PendingSource>,
    pub package_visibility: Vec<PackageSource>,
    pub legacy: LegacySourceEvidence,
}
impl FrameworkAcknowledgement {
    pub fn matches(&self, envelope: &FrameworkEnvelope) -> bool {
        envelope.valid()
            && self.legacy.bounded()
            && self.active_network.bounded()
            && crate::framework_callbacks::sources_bounded(&self.callbacks)
            && crate::framework_pending::sources_bounded(&self.pending_intents)
            && crate::framework_packages::sources_bounded(&self.package_visibility)
            && (envelope.fixture.package_visibility.is_some() || self.package_visibility.is_empty())
            && self.version == FRAMEWORK_PROTOCOL
            && self.session == envelope.session
            && self.core_epoch == envelope.core_epoch
            && self.nonce == envelope.nonce
            && self.generation == envelope.generation
            && self.phase == envelope.phase
            && self.worker_uid == envelope.worker_uid
            && self.worker_pid == envelope.worker_pid
            && self.worker_start_ticks == envelope.worker_start_ticks
            && self.fixture == envelope.fixture
            && self.system_server_pid > 1
            && self.system_server_start_ticks > 0
            && self.hook_sha256 == envelope.expected_hook_sha256
            && self.sources.vpn_handle != 0
            && self.sources.ordinary_handle != 0
            && self.sources.vpn_handle != self.sources.ordinary_handle
            && self.sources.profile_sha256.len() == 64
            && self
                .sources
                .profile_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }
}
impl<T> Sample<Option<T>> {
    /// For controls which need an actual object. Presence checks still use
    /// value() to distinguish a legitimate null reply from a failed call.
    pub(crate) fn object(&self) -> Option<&T> {
        self.value().and_then(Option::as_ref)
    }
}

/// Only the two transports issued by the test are compared. The absence of
/// NOT_VPN is observable even when a reply no longer has the VPN transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityFields {
    pub vpn_transport: bool,
    pub wifi_transport: bool,
    pub not_vpn: bool,
    /// Only the class of the object is relevant. Never collect its session ID.
    pub vpn_transport_info: bool,
}

impl CapabilityFields {
    pub(crate) fn ordinary(&self) -> bool {
        self.wifi_transport && !self.exposes_vpn()
    }

    pub(crate) fn exposes_vpn(&self) -> bool {
        self.vpn_transport || !self.not_vpn || self.vpn_transport_info
    }
}

/// Route observations refer to the exact issued interfaces. The ordinary
/// interface deliberately has an ipsec prefix, so name heuristics are wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkFields {
    pub interface_name: Option<String>,
    pub vpn_route: bool,
    pub ordinary_route: bool,
}

impl LinkFields {
    pub(crate) fn bounded(&self) -> bool {
        self.interface_name
            .as_ref()
            .is_none_or(|n| n.len() <= 64 && !n.chars().any(char::is_control))
    }

    pub(crate) fn ordinary(&self, spec: &FrameworkFixtureSpec) -> bool {
        self.interface_name.as_ref() == Some(&spec.ordinary_interface_name)
            && self.ordinary_route
            && !self.vpn_route
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkObservation {
    pub networks: Sample<Vec<u64>>,
    /// The handle from getNetworkForType(TYPE_VPN), not getNetworkInfo.
    pub network_for_type: Sample<Option<u64>>,
    pub vpn_capabilities: Sample<Option<CapabilityFields>>,
    pub vpn_properties: Sample<Option<LinkFields>>,
    pub ordinary_capabilities: Sample<Option<CapabilityFields>>,
    pub ordinary_properties: Sample<Option<LinkFields>>,
    pub ordinary_capabilities_sha256: Sample<String>,
    pub ordinary_properties_sha256: Sample<String>,
    pub active_network: ActiveNetworkObservation,
    pub callbacks: Vec<CallbackObservation>,
    pub pending_intents: Vec<PendingObservation>,
    pub package_visibility: Vec<PackageObservation>,
    pub legacy: LegacyObservation,
}
impl FrameworkObservation {
    pub fn bounded(&self) -> bool {
        self.legacy.bounded()
            && self.network_for_type.value() != Some(&Some(0))
            && self.active_network.bounded()
            && crate::framework_callbacks::observations_bounded(&self.callbacks)
            && crate::framework_pending::observations_bounded(&self.pending_intents)
            && crate::framework_packages::observations_bounded(&self.package_visibility)
            && self
                .networks
                .value()
                .is_none_or(|v| v.len() <= 256 && !v.contains(&0))
            && [&self.vpn_properties, &self.ordinary_properties]
                .iter()
                .all(|v| {
                    v.value()
                        .and_then(Option::as_ref)
                        .is_none_or(LinkFields::bounded)
                })
            && [
                &self.ordinary_capabilities_sha256,
                &self.ordinary_properties_sha256,
            ]
            .into_iter()
            .all(|v| {
                v.value()
                    .is_none_or(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            })
    }

    // getAllNetworks can repeat a handle in a valid worker message. Keep the
    // original list for leak detection and scope the failed control to Networks.
    fn has_duplicate_networks(&self) -> bool {
        self.networks.value().is_some_and(|handles| {
            let mut seen = std::collections::BTreeSet::new();
            handles.iter().any(|handle| !seen.insert(handle))
        })
    }

    pub fn unavailable() -> Self {
        Self {
            networks: Sample::Error(ProbeError::Unsupported),
            network_for_type: Sample::Error(ProbeError::Unsupported),
            vpn_capabilities: Sample::Error(ProbeError::Unsupported),
            vpn_properties: Sample::Error(ProbeError::Unsupported),
            ordinary_capabilities: Sample::Error(ProbeError::Unsupported),
            ordinary_properties: Sample::Error(ProbeError::Unsupported),
            ordinary_capabilities_sha256: Sample::Error(ProbeError::Unsupported),
            ordinary_properties_sha256: Sample::Error(ProbeError::Unsupported),
            active_network: ActiveNetworkObservation::unavailable(),
            callbacks: vec![],
            pending_intents: vec![],
            package_visibility: vec![],
            legacy: LegacyObservation::unavailable(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkCheck {
    Networks,
    Capabilities,
    LinkProperties,
    LegacyTypeVpn,
    LegacyEnumeration,
    DefaultNetwork,
    Callbacks,
    PendingIntent,
    PackageVisibility,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkControlFailure {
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
    CleanupUnconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", content = "check", rename_all = "snake_case")]
pub enum FrameworkFailureScope {
    Run,
    Check(FrameworkCheck),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkFailure {
    pub scope: FrameworkFailureScope,
    pub phase: Option<FrameworkPhase>,
    pub reason: FrameworkControlFailure,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkPhaseEvidence {
    pub envelope: FrameworkEnvelope,
    pub acknowledgement: FrameworkAcknowledgement,
    pub observation: FrameworkObservation,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkAttribution {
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopedFrameworkResult {
    pub attribution: Option<FrameworkAttribution>,
    pub proven: Vec<FrameworkCheck>,
    pub leaked: Vec<FrameworkCheck>,
    pub failures: Vec<FrameworkFailure>,
}

impl ScopedFrameworkResult {
    pub fn controls(&self) -> Vec<FrameworkControlFailure> {
        let mut controls: Vec<_> = self.failures.iter().map(|f| f.reason).collect();
        controls.sort();
        controls.dedup();
        controls
    }

    pub(crate) fn fail(
        &mut self,
        scope: FrameworkFailureScope,
        phase: Option<FrameworkPhase>,
        reason: FrameworkControlFailure,
    ) {
        self.failures.push(FrameworkFailure {
            scope,
            phase,
            reason,
        });
    }
}
impl FrameworkEnvelope {
    pub fn for_phase(&self, phase: FrameworkPhase) -> Self {
        let mut next = self.clone();
        next.phase = phase;
        next.generation = match phase {
            FrameworkPhase::Prepared => 0,
            FrameworkPhase::Raw => 1,
            FrameworkPhase::Protected => 2,
            FrameworkPhase::Revoked => 3,
        };
        next
    }
}
/// All controls here belong to one query. A failure of a different Android
/// API cannot invalidate an otherwise complete observation.
struct NetworkQuery {
    check: FrameworkCheck,
    quiet: fn(&FrameworkPhaseEvidence) -> bool,
    positive: bool,
    injected: bool,
    visible: Option<bool>,
    exposed_on_ordinary: bool,
    filtered: bool,
    control: Result<(), FrameworkControlFailure>,
}

// A lookup can still yield a Network after its capabilities have been
// sanitized. Any handle is observable, including the ordinary one. Only a
// successful null reply to an injected request establishes absence.
fn network_for_type(
    raw: &FrameworkPhaseEvidence,
    protected: &FrameworkPhaseEvidence,
) -> Result<Option<u64>, FrameworkControlFailure> {
    if !raw.acknowledgement.network_for_type_source
        || !protected.acknowledgement.network_for_type_source
        || raw.observation.network_for_type.object()
            != Some(&raw.acknowledgement.sources.vpn_handle)
    {
        return Err(FrameworkControlFailure::NetworkForTypeUnavailable);
    }
    protected
        .observation
        .network_for_type
        .value()
        .copied()
        .ok_or(FrameworkControlFailure::NetworkForTypeUnavailable)
}

fn network_queries(
    raw: &FrameworkPhaseEvidence,
    protected: &FrameworkPhaseEvidence,
) -> [NetworkQuery; 3] {
    let src = &raw.acknowledgement;
    let ack = &protected.acknowledgement;
    let before = &raw.observation;
    let after = &protected.observation;
    let vpn = src.sources.vpn_handle;
    let ordinary = src.sources.ordinary_handle;
    use FrameworkControlFailure as Failure;
    let fixture = &raw.envelope.fixture;
    let caps = before.vpn_capabilities.object();
    let links = before.vpn_properties.object();
    let cap_control = caps.is_some_and(|c| !c.not_vpn)
        && before
            .ordinary_capabilities
            .object()
            .is_some_and(CapabilityFields::ordinary);
    let route_control = links.is_some_and(|lp| lp.vpn_route)
        && before
            .ordinary_properties
            .object()
            .is_some_and(|lp| lp.ordinary(fixture));
    let ordinary_caps = after.ordinary_capabilities.object();
    let ordinary_links = after.ordinary_properties.object();
    let preserved = |a: &Sample<String>, b: &Sample<String>| {
        (a.value().is_some() && a == b)
            .then_some(())
            .ok_or(Failure::OrdinaryObjectsChanged)
    };
    [
        NetworkQuery {
            check: FrameworkCheck::Networks,
            quiet: |e| {
                let a = &e.acknowledgement;
                !a.networks_source
                    && !a.network_for_type_source
                    && e.observation
                        .network_for_type
                        .value()
                        .is_some_and(|h| *h != Some(a.sources.vpn_handle))
                    && !a.networks_filtered
                    && e.observation.networks.value().is_some_and(|v| {
                        !v.contains(&a.sources.vpn_handle)
                            && !v.contains(&a.sources.ordinary_handle)
                    })
            },
            positive: src.networks_source
                && before.networks.value().is_some_and(|v| v.contains(&vpn)),
            injected: ack.networks_source,
            visible: after.networks.value().map(|v| v.contains(&vpn)),
            exposed_on_ordinary: false,
            filtered: ack.networks_filtered,
            control: network_for_type(raw, protected).and_then(|_| {
                [before, after]
                    .iter()
                    .all(|o| o.networks.value().is_some_and(|v| v.contains(&ordinary)))
                    .then_some(())
                    .ok_or(Failure::OrdinaryObjectsChanged)
            }),
        },
        NetworkQuery {
            check: FrameworkCheck::Capabilities,
            quiet: |e| {
                !e.acknowledgement.capabilities_source
                    && !e.acknowledgement.capabilities_filtered
                    && e.observation.vpn_capabilities.value() == Some(&None)
            },
            positive: src.capabilities_source && caps.is_some_and(|c| c.vpn_transport),
            injected: ack.capabilities_source,
            visible: after.vpn_capabilities.value().map(Option::is_some),
            exposed_on_ordinary: cap_control
                && ordinary_caps.is_some_and(CapabilityFields::exposes_vpn),
            filtered: ack.capabilities_filtered,
            control: if !cap_control {
                Err(Failure::MissingCapabilityControl)
            } else if fixture.vpn_transport_info && !caps.is_some_and(|c| c.vpn_transport_info) {
                Err(Failure::MissingTransportInfoControl)
            } else if !ordinary_caps.is_some_and(CapabilityFields::ordinary) {
                Err(Failure::OrdinaryObjectsChanged)
            } else {
                preserved(
                    &before.ordinary_capabilities_sha256,
                    &after.ordinary_capabilities_sha256,
                )
            },
        },
        NetworkQuery {
            check: FrameworkCheck::LinkProperties,
            quiet: |e| {
                !e.acknowledgement.properties_source
                    && !e.acknowledgement.properties_filtered
                    && e.observation.vpn_properties.value() == Some(&None)
            },
            positive: src.properties_source
                && links.and_then(|lp| lp.interface_name.as_ref()) == Some(&fixture.interface_name),
            injected: ack.properties_source,
            visible: after.vpn_properties.value().map(Option::is_some),
            exposed_on_ordinary: ordinary_links.is_some_and(|lp| {
                lp.interface_name.as_ref() == Some(&fixture.interface_name)
                    || (route_control && lp.vpn_route)
            }),
            filtered: ack.properties_filtered,
            control: if !route_control {
                Err(Failure::MissingRouteControl)
            } else if !ordinary_links.is_some_and(|lp| lp.ordinary(fixture)) {
                Err(Failure::OrdinaryObjectsChanged)
            } else {
                preserved(
                    &before.ordinary_properties_sha256,
                    &after.ordinary_properties_sha256,
                )
            },
        },
    ]
}

fn observed_leaks(phases: &[FrameworkPhaseEvidence]) -> Vec<FrameworkCheck> {
    let Some([prepared, raw, protected]) = phases.get(..3) else {
        return vec![];
    };
    let identity = &prepared.acknowledgement;
    for (e, phase) in [prepared, raw, protected].into_iter().zip([
        FrameworkPhase::Prepared,
        FrameworkPhase::Raw,
        FrameworkPhase::Protected,
    ]) {
        if e.envelope != prepared.envelope.for_phase(phase)
            || !e.acknowledgement.matches(&e.envelope)
            || !e.observation.bounded()
            || e.acknowledgement.sources != identity.sources
            || e.acknowledgement.system_server_pid != identity.system_server_pid
            || e.acknowledgement.system_server_start_ticks != identity.system_server_start_ticks
        {
            return vec![];
        }
    }
    let mut leaked: Vec<_> = network_queries(raw, protected)
        .into_iter()
        .filter(|q| q.positive && q.injected && (q.visible == Some(true) || q.exposed_on_ordinary))
        .map(|q| q.check)
        .collect();
    if let Ok(Some(_)) = network_for_type(raw, protected)
        && !leaked.contains(&FrameworkCheck::Networks)
    {
        leaked.push(FrameworkCheck::Networks);
    }
    leaked.extend(crate::framework_legacy::observed_leaks(raw, protected));
    if crate::framework_default::leaked(raw, protected) {
        leaked.push(FrameworkCheck::DefaultNetwork);
    }
    if crate::framework_callbacks::leaked(raw, protected) {
        leaked.push(FrameworkCheck::Callbacks);
    }
    if crate::framework_pending::leaked(raw, protected) {
        leaked.push(FrameworkCheck::PendingIntent);
    }
    if crate::framework_packages::leaked(raw, protected) {
        leaked.push(FrameworkCheck::PackageVisibility);
    }
    leaked
}
/// Scoped synchronous scenarios and legacy queries. Leaks survive cleanup failure.
pub fn evaluate_framework(
    phases: &[FrameworkPhaseEvidence],
    cleanup: bool,
) -> ScopedFrameworkResult {
    use FrameworkCheck as V;
    use FrameworkControlFailure as F;
    use FrameworkFailureScope as Scope;
    let mut result = ScopedFrameworkResult {
        leaked: observed_leaks(phases),
        attribution: phases
            .first()
            .filter(|e| {
                e.envelope.phase == FrameworkPhase::Prepared
                    && e.acknowledgement.matches(&e.envelope)
            })
            .map(|e| FrameworkAttribution {
                session: e.envelope.session,
                core_epoch: e.envelope.core_epoch,
                boot_id: e.envelope.boot_id.clone(),
                worker_uid: e.envelope.worker_uid,
                worker_pid: e.envelope.worker_pid,
                worker_start_ticks: e.envelope.worker_start_ticks,
                system_server_pid: e.acknowledgement.system_server_pid,
                system_server_start_ticks: e.acknowledgement.system_server_start_ticks,
                hook_source_sha256: e.acknowledgement.hook_sha256.clone(),
                source_profile_sha256: e.acknowledgement.sources.profile_sha256.clone(),
            }),
        ..Default::default()
    };
    if !cleanup {
        result.fail(Scope::Run, None, F::CleanupUnconfirmed);
    }
    let [prepared, raw, protected, revoked] = phases else {
        result.fail(Scope::Run, None, F::MissingNegativeControl);
        return result;
    };
    for (e, phase) in phases.iter().zip([
        FrameworkPhase::Prepared,
        FrameworkPhase::Raw,
        FrameworkPhase::Protected,
        FrameworkPhase::Revoked,
    ]) {
        if e.envelope != prepared.envelope.for_phase(phase)
            || !e.acknowledgement.matches(&e.envelope)
            || !e.observation.bounded()
        {
            result.fail(Scope::Run, None, F::InvalidEnvelope);
            return result;
        }
    }
    let original = &prepared.acknowledgement;
    if phases.iter().any(|e| {
        e.acknowledgement.system_server_pid != original.system_server_pid
            || e.acknowledgement.system_server_start_ticks != original.system_server_start_ticks
            || e.acknowledgement.hook_sha256 != original.hook_sha256
    }) {
        result.fail(Scope::Run, None, F::IdentityChanged);
        return result;
    }
    if phases
        .iter()
        .any(|e| e.acknowledgement.sources != original.sources)
    {
        result.fail(Scope::Run, None, F::SourceChanged);
        return result;
    }
    for query in network_queries(raw, protected) {
        let scope = Scope::Check(query.check);
        if query.check == V::Networks
            && let Some(phase) = phases
                .iter()
                .find(|e| e.observation.has_duplicate_networks())
        {
            result.fail(scope, Some(phase.envelope.phase), F::InvalidEnvelope);
        } else if let Some(phase) = [prepared, revoked].into_iter().find(|e| !(query.quiet)(e)) {
            let reason = if query.check == V::Networks
                && phase.observation.network_for_type.value().is_none()
            {
                F::NetworkForTypeUnavailable
            } else {
                F::MissingNegativeControl
            };
            result.fail(scope, Some(phase.envelope.phase), reason);
        } else if !query.positive {
            result.fail(scope, Some(FrameworkPhase::Raw), F::MissingPositiveControl);
        } else if !query.injected {
            result.fail(
                scope,
                Some(FrameworkPhase::Protected),
                F::MissingPositiveControl,
            );
        } else if query.visible.is_none() {
            result.fail(scope, Some(FrameworkPhase::Protected), F::ProbeUnavailable);
        } else if let Err(reason) = query.control {
            result.fail(scope, None, reason);
        } else if !query.filtered {
            result.fail(
                scope,
                Some(FrameworkPhase::Protected),
                F::ProductionPathNotObserved,
            );
        } else if cleanup && query.visible == Some(false) && !result.leaked.contains(&query.check) {
            result.proven.push(query.check);
        }
    }
    let legacy = crate::framework_legacy::evaluate_legacy(phases, cleanup);
    result.proven.extend(legacy.proven);
    result.leaked.extend(legacy.leaked);
    result.failures.extend(legacy.failures);
    match crate::framework_default::evaluate([prepared, raw, protected, revoked]) {
        Ok(()) if cleanup => result.proven.push(V::DefaultNetwork),
        Ok(()) => {}
        Err(failure) => result.fail(Scope::Check(V::DefaultNetwork), None, failure),
    }
    match crate::framework_callbacks::evaluate([prepared, raw, protected, revoked]) {
        Ok(()) if cleanup => result.proven.push(V::Callbacks),
        Ok(()) => {}
        Err((phase, failure)) => result.fail(Scope::Check(V::Callbacks), Some(phase), failure),
    }
    match crate::framework_pending::evaluate([prepared, raw, protected, revoked]) {
        Ok(()) if cleanup => result.proven.push(V::PendingIntent),
        Ok(()) => {}
        Err((phase, failure)) => result.fail(Scope::Check(V::PendingIntent), Some(phase), failure),
    }
    if prepared.envelope.fixture.package_visibility.is_some() {
        match crate::framework_packages::evaluate([prepared, raw, protected, revoked]) {
            Ok(()) if cleanup => result.proven.push(V::PackageVisibility),
            Ok(()) => {}
            Err(failure) => result.fail(Scope::Check(V::PackageVisibility), None, failure),
        }
    }
    result.leaked.sort();
    result.leaked.dedup();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn envelope() -> FrameworkEnvelope {
        FrameworkEnvelope {
            version: FRAMEWORK_PROTOCOL,
            session: 9,
            core_epoch: 7,
            boot_id: "12345678-1234-1234-1234-123456789abc".into(),
            nonce: "a".repeat(64),
            expected_hook_sha256: "c".repeat(64),
            worker_uid: 10123,
            worker_pid: 444,
            worker_start_ticks: 1234,
            expires_boot_ms: 25_000,
            generation: 0,
            phase: FrameworkPhase::Prepared,
            fixture: FrameworkFixtureSpec {
                vpn_net_id: 0x6000_0001,
                ordinary_net_id: 0x6000_0002,
                interface_name: "tun000000000009".into(),
                mtu: 1543,
                ordinary_interface_name: "ipsec0000000009".into(),
                ordinary_mtu: 1519,
                vpn_transport_info: true,
                package_visibility: None,
            },
        }
    }
    fn caps(vpn: bool) -> CapabilityFields {
        CapabilityFields {
            vpn_transport: vpn,
            wifi_transport: !vpn,
            not_vpn: !vpn,
            vpn_transport_info: vpn,
        }
    }
    fn links(vpn: bool) -> LinkFields {
        let spec = envelope().fixture;
        LinkFields {
            interface_name: Some(if vpn {
                spec.interface_name
            } else {
                spec.ordinary_interface_name
            }),
            vpn_route: vpn,
            ordinary_route: !vpn,
        }
    }
    fn phases() -> Vec<FrameworkPhaseEvidence> {
        let base = envelope();
        let source = FrameworkSourceIdentity {
            vpn_handle: 101,
            ordinary_handle: 102,
            profile_sha256: "d".repeat(64),
        };
        [
            FrameworkPhase::Prepared,
            FrameworkPhase::Raw,
            FrameworkPhase::Protected,
            FrameworkPhase::Revoked,
        ]
        .into_iter()
        .map(|phase| {
            let active = matches!(phase, FrameworkPhase::Raw | FrameworkPhase::Protected);
            let raw = phase == FrameworkPhase::Raw;
            let protected = phase == FrameworkPhase::Protected;
            FrameworkPhaseEvidence {
                envelope: base.for_phase(phase),
                acknowledgement: FrameworkAcknowledgement {
                    version: FRAMEWORK_PROTOCOL,
                    session: 9,
                    core_epoch: 7,
                    nonce: base.nonce.clone(),
                    generation: base.for_phase(phase).generation,
                    phase,
                    worker_uid: base.worker_uid,
                    worker_pid: base.worker_pid,
                    worker_start_ticks: base.worker_start_ticks,
                    sources: source.clone(),
                    fixture: base.fixture.clone(),
                    system_server_pid: 99,
                    system_server_start_ticks: 555,
                    hook_sha256: base.expected_hook_sha256.clone(),
                    networks_source: active,
                    network_for_type_source: active,
                    capabilities_source: active,
                    properties_source: active,
                    networks_filtered: protected,
                    capabilities_filtered: protected,
                    properties_filtered: protected,
                    active_network: ActiveNetworkSource::default(),
                    callbacks: vec![],
                    pending_intents: vec![],
                    package_visibility: vec![],
                    legacy: LegacySourceEvidence::default(),
                },
                observation: FrameworkObservation {
                    network_for_type: Sample::Value(raw.then_some(101)),
                    networks: Sample::Value(if raw {
                        vec![11, 101, 102]
                    } else if protected {
                        vec![11, 102]
                    } else {
                        vec![11]
                    }),
                    vpn_capabilities: Sample::Value(raw.then(|| caps(true))),
                    vpn_properties: Sample::Value(raw.then(|| links(true))),
                    ordinary_capabilities: Sample::Value(Some(caps(false))),
                    ordinary_properties: Sample::Value(active.then(|| links(false))),
                    ordinary_capabilities_sha256: Sample::Value("1".repeat(64)),
                    ordinary_properties_sha256: Sample::Value("2".repeat(64)),
                    active_network: ActiveNetworkObservation::unavailable(),
                    callbacks: vec![],
                    pending_intents: vec![],
                    package_visibility: vec![],
                    legacy: LegacyObservation::unavailable(),
                },
            }
        })
        .collect()
    }
    fn legacy_phases() -> Vec<FrameworkPhaseEvidence> {
        use crate::framework_legacy::{LegacyNetworkInfo, LegacyOrdinary};
        let mut phases = phases();
        for (index, phase) in phases.iter_mut().enumerate() {
            let active = matches!(index, 1 | 2);
            let raw = index == 1;
            let info = LegacyNetworkInfo {
                network_type: 17,
                state: if raw { "CONNECTED" } else { "DISCONNECTED" }.into(),
                detailed_state: if raw { "CONNECTED" } else { "DISCONNECTED" }.into(),
                fixture: raw,
            };
            let ordinary = LegacyOrdinary {
                count: u32::from(active),
                sha256: format!("{index:064x}"),
                fixture_present: active,
            };
            phase.acknowledgement.legacy = LegacySourceEvidence {
                type_calls: 1,
                enumeration_calls: 1,
                type_started_boot_ns: 1000,
                enumeration_started_boot_ns: 2000,
                type_source: active,
                enumeration_source: active,
                type_normalized: index == 2,
                enumeration_normalized: index == 2,
                enumeration_count: active.then_some(2),
                ordinary: active.then_some(ordinary.clone()),
            };
            phase.observation.legacy = LegacyObservation {
                type_window: Some(crate::framework_legacy::LegacyCallWindow {
                    started_boot_ns: 900,
                    finished_boot_ns: 1100,
                }),
                enumeration_window: Some(crate::framework_legacy::LegacyCallWindow {
                    started_boot_ns: 1900,
                    finished_boot_ns: 2100,
                }),
                type_info: Sample::Value(active.then_some(info.clone())),
                enumeration: Sample::Value(if active {
                    vec![
                        info,
                        LegacyNetworkInfo {
                            network_type: 1,
                            state: "CONNECTED".into(),
                            detailed_state: "CONNECTED".into(),
                            fixture: false,
                        },
                    ]
                } else {
                    vec![]
                }),
                ordinary: Sample::Value(ordinary),
            };
        }
        phases
    }

    fn active_phases() -> Vec<FrameworkPhaseEvidence> {
        use crate::framework_legacy::LegacyCallWindow;

        let mut evidence = legacy_phases();
        for (index, phase) in evidence.iter_mut().enumerate() {
            let active = matches!(index, 1 | 2);
            let raw = index == 1;
            phase.acknowledgement.active_network = ActiveNetworkSource {
                calls: 1,
                started_boot_ns: 3_100,
                original_handle: active.then_some(11),
                replaced: index == 2,
                info_source: active,
            };
            phase.observation.active_network = ActiveNetworkObservation {
                window: Some(LegacyCallWindow {
                    started_boot_ns: 3_000,
                    finished_boot_ns: 3_200,
                }),
                handle: Sample::Value(Some(if raw { 101 } else { 11 })),
                capabilities: Sample::Value(Some(caps(raw))),
                info: Sample::Value(Some(crate::framework_legacy::LegacyNetworkInfo {
                    network_type: if raw { 17 } else { 1 },
                    state: "CONNECTED".into(),
                    detailed_state: "CONNECTED".into(),
                    fixture: raw,
                })),
            };
        }
        evidence
    }

    #[test]
    fn active_info_must_describe_the_visible_network_even_if_vpn_type_is_disconnected() {
        use super::FrameworkCheck::*;
        for connected in [true, false] {
            let mut evidence = active_phases();
            // Both the raw VPN and the inactive VPN type entry contradict an
            // active Wi-Fi handle. The by-type query itself remains correct.
            evidence[2].observation.active_network.info = evidence[if connected { 1 } else { 2 }]
                .observation
                .legacy
                .type_info
                .clone();
            let verdict = evaluate_framework(&evidence, true);
            assert_eq!(verdict.leaked, [DefaultNetwork]);
            assert!(!verdict.proven.contains(&DefaultNetwork));
            for other in [LegacyTypeVpn, LegacyEnumeration, Capabilities, Networks] {
                assert!(verdict.proven.contains(&other));
            }
            evidence[2].observation.active_network.capabilities =
                Sample::Error(ProbeError::Timeout);
            assert_eq!(
                evaluate_framework(&evidence[..3], false).leaked,
                [DefaultNetwork]
            );
            evidence[2].acknowledgement.active_network.info_source = false;
            assert!(evaluate_framework(&evidence, true).leaked.is_empty());
        }
    }

    #[test]
    fn active_info_controls_stay_local_and_cannot_erase_a_modern_handle_leak() {
        use FrameworkCheck::DefaultNetwork;
        let valid = active_phases();
        let mut other = evaluate_framework(&valid, true).proven;
        assert!(other.contains(&DefaultNetwork));
        other.retain(|c| *c != DefaultNetwork);
        for index in 0..4 {
            for missing in [Sample::Value(None), Sample::Error(ProbeError::Timeout)] {
                let mut evidence = valid.clone();
                evidence[index].observation.active_network.info = missing;
                let result = evaluate_framework(&evidence, true);
                assert!(result.leaked.is_empty());
                assert_eq!(result.proven, other);
                evidence[2].observation.active_network.handle = Sample::Value(Some(101));
                assert_eq!(evaluate_framework(&evidence, true).leaked, [DefaultNetwork]);
            }
            let mut evidence = valid.clone();
            evidence[index].acknowledgement.active_network.info_source ^= true;
            assert_eq!(evaluate_framework(&evidence, true).proven, other);
        }

        let mut mismatch = valid;
        let Sample::Value(Some(info)) = &mut mismatch[2].observation.active_network.info else {
            unreachable!()
        };
        info.network_type = 0;
        let result = evaluate_framework(&mismatch, true);
        assert!(result.leaked.is_empty());
        assert_eq!(result.proven, other);
        assert!(result.failures.contains(&FrameworkFailure {
            scope: FrameworkFailureScope::Check(DefaultNetwork),
            phase: None,
            reason: FrameworkControlFailure::ActiveNetworkMismatch,
        }));
    }

    #[test]
    fn active_network_needs_an_independent_cover_and_preserves_observed_leaks() {
        let check = FrameworkCheck::DefaultNetwork;
        let evidence = active_phases();
        let passes = evaluate_framework(&evidence, true);
        assert!(passes.proven.contains(&check));
        assert!(
            crate::assessment::framework_checks(&passes.proven, true)
                .contains(&crate::RequiredCheck::FrameworkDefaultNetwork)
        );
        assert!(!evaluate_framework(&evidence, false).proven.contains(&check));
        let mut real_vpn = active_phases();
        for phase in &mut real_vpn[1..=2] {
            phase.acknowledgement.active_network.original_handle = Some(104);
        }
        assert!(evaluate_framework(&real_vpn, true).proven.contains(&check));
        let mut offline = active_phases();
        for (index, phase) in offline.iter_mut().enumerate() {
            phase.acknowledgement.active_network.original_handle =
                matches!(index, 1 | 2).then_some(102);
            if index != 1 {
                phase.observation.active_network.handle = Sample::Value(Some(102));
            }
        }
        assert!(evaluate_framework(&offline, true).proven.contains(&check));
        offline[2].observation.active_network.handle = Sample::Value(Some(11));
        assert!(!evaluate_framework(&offline, true).proven.contains(&check));
        let mut missing_flag = active_phases();
        for (index, phase) in missing_flag.iter_mut().enumerate() {
            if index != 1 {
                phase.observation.active_network.handle = Sample::Value(Some(102));
            }
            if matches!(index, 1 | 2) {
                phase.acknowledgement.active_network.original_handle = Some(102);
            }
        }
        missing_flag[2].observation.active_network.capabilities =
            Sample::Value(Some(CapabilityFields {
                not_vpn: false,
                ..caps(false)
            }));
        let result = evaluate_framework(&missing_flag, true);
        assert_eq!(result.leaked, [check]);
        assert!(!result.proven.contains(&check));
        assert!(result.proven.contains(&FrameworkCheck::Capabilities));
        for change in 0..10 {
            let mut evidence = active_phases();
            match change {
                0 => evidence[1].acknowledgement.active_network.original_handle = None,
                1 => evidence[2].acknowledgement.active_network.replaced = false,
                2 => evidence[2].acknowledgement.active_network.calls = 2,
                3 => evidence[2].acknowledgement.active_network.started_boot_ns = 2_999,
                4 => evidence[2].observation.active_network.handle = Sample::Value(None),
                5 => evidence[2].observation.active_network.handle = Sample::Value(Some(102)),
                6 => {
                    evidence[2].observation.active_network.capabilities =
                        Sample::Value(Some(caps(true)))
                }
                7 => evidence[3].observation.active_network.handle = Sample::Value(Some(12)),
                8 => evidence[2].acknowledgement.active_network.original_handle = Some(104),
                _ => evidence[0].observation.active_network.handle = Sample::Value(Some(102)),
            }
            let result = evaluate_framework(&evidence, true);
            assert!(!result.proven.contains(&check), "change={change}");
            assert!(result.proven.contains(&FrameworkCheck::Networks));
        }
        let mut leaked = active_phases();
        leaked[2].acknowledgement.active_network.replaced = false;
        leaked[2].observation.active_network.handle =
            leaked[1].observation.active_network.handle.clone();
        let fails = evaluate_framework(&leaked[..3], false);
        assert!(fails.leaked.contains(&check));
        assert!(!fails.proven.contains(&check));
    }
    fn callback_phases() -> Vec<FrameworkPhaseEvidence> {
        use crate::framework_callbacks::{CallbackEvent::*, CallbackRegistration::*};
        let mut evidence = legacy_phases();
        for (i, phase) in evidence.iter_mut().enumerate() {
            for registration in [Listen, Default, Request] {
                let mut events = vec![];
                if i == 1 {
                    events.extend([
                        Available { handle: 101 },
                        Capabilities {
                            handle: 101,
                            value: caps(true),
                        },
                        Properties {
                            handle: 101,
                            value: links(true),
                        },
                        Lost { handle: 101 },
                    ]);
                }
                events.extend([
                    Available { handle: 102 },
                    Capabilities {
                        handle: 102,
                        value: caps(false),
                    },
                    Properties {
                        handle: 102,
                        value: links(false),
                    },
                ]);
                phase.observation.callbacks.push(CallbackObservation {
                    registration,
                    events,
                });
                if matches!(i, 1 | 2) {
                    phase.acknowledgement.callbacks.push(CallbackSource {
                        registration,
                        ordinary_handle: 102,
                        available_handled: i == 2,
                        lost_handled: i == 2,
                    });
                }
            }
        }
        evidence
    }

    #[test]
    fn vpn_type_lookup_needs_a_real_source_and_a_successful_null_reply() {
        use FrameworkCheck::*;
        let mut unsupported = phases();
        for phase in &mut unsupported {
            phase.observation.network_for_type = Sample::Error(ProbeError::Unsupported);
        }
        let result = evaluate_framework(&unsupported, true);
        assert_eq!(result.proven, [Capabilities, LinkProperties]);
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::NetworkForTypeUnavailable)
        );
        for step in [1, 2] {
            for missing in [false, true] {
                let mut evidence = phases();
                if missing {
                    evidence[step].acknowledgement.network_for_type_source = false;
                } else {
                    evidence[step].observation.network_for_type =
                        Sample::Error(ProbeError::Unsupported);
                }
                let result = evaluate_framework(&evidence, true);
                assert_eq!(result.proven, [Capabilities, LinkProperties]);
                assert!(result.leaked.is_empty());
                assert!(
                    result
                        .controls()
                        .contains(&FrameworkControlFailure::NetworkForTypeUnavailable)
                );
            }
        }
        let mut evidence = phases();
        evidence[1].observation.network_for_type = Sample::Value(Some(102));
        assert!(
            !evaluate_framework(&evidence, true)
                .proven
                .contains(&Networks)
        );
        for reply in [101, 102, 11] {
            let mut evidence = phases();
            evidence[2].observation.network_for_type = Sample::Value(Some(reply));
            let result = evaluate_framework(&evidence, true);
            assert_eq!(result.leaked, [Networks]);
            assert_eq!(result.proven, [Capabilities, LinkProperties]);
            // The by-type query stands on its own if enumeration later fails.
            evidence[2].observation.networks = Sample::Error(ProbeError::Timeout);
            assert_eq!(evaluate_framework(&evidence[..3], false).leaked, [Networks]);
        }
        let mut quiet = phases();
        quiet[0].observation.network_for_type = Sample::Value(Some(11));
        assert!(evaluate_framework(&quiet, true).proven.contains(&Networks));
        quiet[3].observation.network_for_type = Sample::Value(Some(101));
        assert!(!evaluate_framework(&quiet, true).proven.contains(&Networks));
    }

    #[test]
    fn transport_info_is_an_independent_signal_even_when_both_flags_are_clean() {
        use FrameworkCheck::*;
        let mut missing = phases();
        missing[1].observation.vpn_capabilities = Sample::Value(Some(CapabilityFields {
            vpn_transport_info: false,
            ..caps(true)
        }));
        let result = evaluate_framework(&missing, true);
        assert_eq!(result.proven, [Networks, LinkProperties]);
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::MissingTransportInfoControl)
        );
        for phase in &mut missing {
            phase.envelope.fixture.vpn_transport_info = false;
            phase.acknowledgement.fixture.vpn_transport_info = false;
        }
        assert!(
            evaluate_framework(&missing, true)
                .proven
                .contains(&Capabilities)
        );

        let exposed = CapabilityFields {
            vpn_transport_info: true,
            ..caps(false)
        };
        let mut evidence = phases();
        evidence[2].observation.ordinary_capabilities = Sample::Value(Some(exposed));
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.leaked, [Capabilities]);
        assert_eq!(result.proven, [Networks, LinkProperties]);
        let mut evidence = callback_phases();
        evidence[2].observation.callbacks[0].events.push(
            crate::framework_callbacks::CallbackEvent::Capabilities {
                handle: 102,
                value: exposed,
            },
        );
        assert_eq!(
            evaluate_framework(&evidence[..3], false).leaked,
            [Callbacks]
        );
    }

    #[test]
    fn flag_and_route_need_real_controls_and_are_checked_on_the_ordinary_network() {
        use FrameworkCheck::*;
        let mut evidence = phases();
        evidence[1].observation.vpn_capabilities = Sample::Value(Some(CapabilityFields {
            not_vpn: true,
            ..caps(true)
        }));
        evidence[1].observation.vpn_properties = Sample::Value(Some(LinkFields {
            vpn_route: false,
            ..links(true)
        }));
        let missing = evaluate_framework(&evidence, true);
        assert_eq!(missing.proven, [Networks]);
        assert!(
            missing
                .controls()
                .contains(&FrameworkControlFailure::MissingCapabilityControl)
        );
        assert!(
            missing
                .controls()
                .contains(&FrameworkControlFailure::MissingRouteControl)
        );
        assert!(missing.leaked.is_empty());

        let mut evidence = phases();
        let ordinary = &mut evidence[2].observation;
        ordinary.ordinary_properties = Sample::Value(Some(LinkFields {
            ordinary_route: false,
            ..links(false)
        }));
        let empty = evaluate_framework(&evidence, true);
        assert_eq!(empty.proven, [Networks, Capabilities]);
        assert!(empty.leaked.is_empty());
        evidence[2].observation.ordinary_properties = Sample::Value(Some(LinkFields {
            vpn_route: true,
            ..links(false)
        }));
        evidence[2].observation.ordinary_capabilities = Sample::Value(Some(CapabilityFields {
            not_vpn: false,
            ..caps(false)
        }));
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.proven, [Networks]);
        assert_eq!(result.leaked, [Capabilities, LinkProperties]);
        assert_eq!(
            evaluate_framework(&evidence[..3], false).leaked,
            result.leaked
        );
    }

    #[test]
    fn callbacks_match_sync_by_handle_and_keep_earlier_mismatches() {
        use crate::framework_callbacks::CallbackEvent::*;
        let check = FrameworkCheck::Callbacks;
        for (index, edit) in [
            Properties {
                handle: 102,
                value: LinkFields {
                    interface_name: None,
                    ..links(false)
                },
            },
            Properties {
                handle: 102,
                value: LinkFields {
                    interface_name: Some("wlan0".into()),
                    ..links(false)
                },
            },
            Properties {
                handle: 102,
                value: LinkFields {
                    ordinary_route: false,
                    ..links(false)
                },
            },
            Capabilities {
                handle: 102,
                value: CapabilityFields {
                    wifi_transport: false,
                    ..caps(false)
                },
            },
        ]
        .into_iter()
        .enumerate()
        {
            let mut evidence = callback_phases();
            evidence[2].observation.callbacks[index % 3]
                .events
                .insert(1, edit);
            let result = evaluate_framework(&evidence, true);
            assert!(result.leaked.is_empty());
            assert!(!result.proven.contains(&check));
            assert!(result.proven.contains(&FrameworkCheck::LinkProperties));
            assert!(result.failures.contains(&FrameworkFailure {
                scope: FrameworkFailureScope::Check(check),
                phase: Some(FrameworkPhase::Protected),
                reason: FrameworkControlFailure::CallbackMismatch
            }));
        }
        let mut missing = callback_phases();
        missing[2].observation.callbacks[1].events[2] = Properties {
            handle: 77,
            value: links(false),
        };
        assert!(!evaluate_framework(&missing, true).proven.contains(&check));
        for event in [
            Capabilities {
                handle: 102,
                value: CapabilityFields {
                    not_vpn: false,
                    ..caps(false)
                },
            },
            Properties {
                handle: 102,
                value: LinkFields {
                    vpn_route: true,
                    ..links(false)
                },
            },
        ] {
            let mut leak = callback_phases();
            leak[2].observation.callbacks[1].events.insert(1, event);
            assert_eq!(evaluate_framework(&leak[..3], false).leaked, [check]);
            assert_eq!(evaluate_framework(&leak, true).leaked, [check]);
        }
    }

    #[test]
    fn callbacks_require_all_registrations_and_real_delivery_in_both_phases() {
        use crate::framework_callbacks::CallbackEvent::{Available, Lost};
        let mut evidence = callback_phases();
        let check = FrameworkCheck::Callbacks;
        let passes = evaluate_framework(&evidence, true);
        assert!(passes.proven.contains(&check));
        assert!(
            crate::assessment::framework_checks(&passes.proven, true)
                .contains(&crate::RequiredCheck::FrameworkCallbacks)
        );
        for change in 0..5 {
            let mut invalid = evidence.clone();
            match change {
                0 => {
                    invalid[1].acknowledgement.callbacks.pop();
                }
                1 => invalid[2].acknowledgement.callbacks[0].available_handled = false,
                2 => invalid[1].observation.callbacks[1].events.swap(0, 3),
                3 => invalid[2].observation.callbacks[2]
                    .events
                    .push(Lost { handle: 102 }),
                _ => invalid[3].observation.callbacks[0].events.clear(),
            }
            assert!(
                !evaluate_framework(&invalid, true).proven.contains(&check),
                "case {change}"
            );
        }
        for phase in [0, 3] {
            let mut missing = evidence.clone();
            let request = missing[phase].observation.callbacks.pop().unwrap();
            let evaluate = |samples: &[FrameworkPhaseEvidence]| {
                crate::framework_callbacks::evaluate([
                    &samples[0],
                    &samples[1],
                    &samples[2],
                    &samples[3],
                ])
            };
            let phase_name = missing[phase].envelope.phase;
            let unavailable = Err((phase_name, FrameworkControlFailure::ProbeUnavailable));
            assert_eq!(evaluate(&missing), unavailable);
            missing[phase]
                .observation
                .callbacks
                .push(CallbackObservation {
                    events: vec![],
                    ..request
                });
            assert_eq!(evaluate(&missing), unavailable);
            missing[phase].observation.callbacks[2]
                .events
                .push(Available { handle: 103 });
            assert_eq!(
                evaluate(&missing),
                Err((phase_name, FrameworkControlFailure::MissingNegativeControl))
            );
        }
        // A delivered VPN event remains a leak even when no ordinary event
        // arrived in that Protected registration.
        evidence[2].observation.callbacks[2].events = vec![Lost { handle: 101 }];
        let leak = evaluate_framework(&evidence[..3], false);
        assert!(leak.leaked.contains(&check));
        assert!(!leak.proven.contains(&check));
    }

    #[test]
    fn pending_intents_require_one_broadcast_and_the_distinct_production_branches() {
        use crate::framework_pending::PendingRegistration::*;
        let mut evidence = legacy_phases();
        for (phase, value) in evidence.iter_mut().enumerate() {
            for registration in [Listen, Request] {
                value.observation.pending_intents.push(PendingObservation {
                    registration,
                    handles: vec![if phase == 1 { 101 } else { 102 }],
                    malformed: false,
                });
                if matches!(phase, 1 | 2) {
                    value.acknowledgement.pending_intents.push(PendingSource {
                        registration,
                        ordinary_handle: 102,
                        suppressed: phase == 2 && registration == Listen,
                        cover_handle: (phase == 2 && registration == Request).then_some(102),
                    });
                }
            }
        }
        let check = FrameworkCheck::PendingIntent;
        let proof = evaluate_framework(&evidence, true);
        assert!(proof.proven.contains(&check));
        assert!(
            crate::assessment::framework_checks(&proof.proven, true)
                .contains(&crate::RequiredCheck::FrameworkPendingIntent)
        );
        for change in 0..7 {
            let mut invalid = evidence.clone();
            match change {
                0 => invalid[1].observation.pending_intents[0].handles.clear(),
                1 => invalid[2].acknowledgement.pending_intents[0].suppressed = false,
                2 => invalid[2].acknowledgement.pending_intents[1].cover_handle = Some(12),
                3 => invalid[2].observation.pending_intents[1].malformed = true,
                4 => invalid[2].observation.pending_intents[1].handles.push(102),
                5 => invalid[3].observation.pending_intents[0].handles.clear(),
                _ => invalid[3].observation.pending_intents[0].handles = vec![103],
            }
            let actual = crate::framework_pending::evaluate([
                &invalid[0],
                &invalid[1],
                &invalid[2],
                &invalid[3],
            ]);
            if change == 5 {
                assert_eq!(
                    actual,
                    Err((
                        FrameworkPhase::Revoked,
                        FrameworkControlFailure::ProbeUnavailable
                    ))
                );
            }
            if change == 6 {
                assert_eq!(
                    actual,
                    Err((
                        FrameworkPhase::Revoked,
                        FrameworkControlFailure::MissingNegativeControl
                    ))
                );
            }
            let result = evaluate_framework(&invalid, true);
            assert!(!result.proven.contains(&check), "case {change}");
            assert!(result.proven.contains(&FrameworkCheck::Networks));
        }
        evidence[2].observation.pending_intents[0].handles.push(101);
        let leak = evaluate_framework(&evidence[..3], false);
        assert!(leak.leaked.contains(&check));
        assert!(!leak.proven.contains(&check));
    }
    #[test]
    fn package_visibility_requires_real_lookups_and_stable_unrelated_packages() {
        use crate::framework_packages::PackageQuery::*;
        let mut evidence = legacy_phases();
        for (index, phase) in evidence.iter_mut().enumerate() {
            phase.envelope.fixture.package_visibility = Some(PACKAGE_VISIBILITY_TARGET.into());
            phase.acknowledgement.fixture = phase.envelope.fixture.clone();
            let protected = index == 2;
            for query in [
                PackageInfo,
                ApplicationInfo,
                InstalledPackages,
                InstalledApplications,
            ] {
                phase
                    .acknowledgement
                    .package_visibility
                    .push(PackageSource {
                        query,
                        filtered: protected,
                    });
                phase
                    .observation
                    .package_visibility
                    .push(PackageObservation {
                        query,
                        target_present: !protected,
                        ordinary_present: true,
                        remaining_sha256: matches!(
                            query,
                            InstalledPackages | InstalledApplications
                        )
                        .then(|| "4".repeat(64)),
                    });
            }
        }
        let check = FrameworkCheck::PackageVisibility;
        let result = evaluate_framework(&evidence, true);
        assert!(result.proven.contains(&check));
        assert!(
            crate::assessment::framework_checks(&result.proven, true)
                .contains(&crate::RequiredCheck::PackageVisibility)
        );
        for change in 0..5 {
            let mut invalid = evidence.clone();
            match change {
                0 => invalid[1].acknowledgement.package_visibility.clear(),
                1 => invalid[2].acknowledgement.package_visibility[0].filtered = false,
                2 => invalid[2].observation.package_visibility[0].ordinary_present = false,
                3 => {
                    invalid[2].observation.package_visibility[2].remaining_sha256 =
                        Some("5".repeat(64))
                }
                _ => invalid[3].observation.package_visibility[0].target_present = false,
            }
            let result = evaluate_framework(&invalid, true);
            assert!(!result.proven.contains(&check), "case {change}");
            assert!(result.proven.contains(&FrameworkCheck::Networks));
        }
        evidence[2].observation.package_visibility[3].target_present = true;
        let leak = evaluate_framework(&evidence[..3], false);
        assert!(leak.leaked.contains(&check));
        assert!(!leak.proven.contains(&check));
    }

    #[test]
    fn legacy_apis_require_both_production_paths_and_per_invocation_preservation() {
        use FrameworkCheck as V;
        let phases = legacy_phases();
        let result = evaluate_framework(&phases, true);
        assert_eq!(
            result.controls(),
            vec![
                FrameworkControlFailure::MissingNegativeControl,
                FrameworkControlFailure::MissingPositiveControl,
            ]
        );
        assert_eq!(
            result.proven,
            vec![
                V::Networks,
                V::Capabilities,
                V::LinkProperties,
                V::LegacyTypeVpn,
                V::LegacyEnumeration
            ]
        );
        assert!(crate::assessment::framework_checks(&[V::LegacyTypeVpn], true).is_empty());
        assert!(crate::assessment::framework_checks(&[V::LegacyEnumeration], true).is_empty());
        assert_eq!(
            crate::assessment::framework_checks(&result.proven, true).len(),
            4
        );
        for edit in 0..8 {
            let mut bad = phases.clone();
            match edit {
                0 => bad[1].acknowledgement.legacy.type_source = false,
                1 => bad[2].acknowledgement.legacy.type_normalized = false,
                2 => bad[2].observation.legacy.type_info = Sample::Value(None),
                3 => {
                    if let Sample::Value(Some(info)) = &mut bad[2].observation.legacy.type_info {
                        info.network_type = 1;
                    }
                }
                4 => bad[2].acknowledgement.legacy.enumeration_source = false,
                5 => bad[2].acknowledgement.legacy.enumeration_normalized = false,
                6 => bad[2].acknowledgement.legacy.enumeration_count = Some(3),
                _ => {
                    if let Sample::Value(ordinary) = &mut bad[2].observation.legacy.ordinary {
                        ordinary.sha256 = "f".repeat(64);
                    }
                }
            }
            let result = evaluate_framework(&bad, true);
            assert!(!result.controls().is_empty(), "edit={edit}");
            assert!(
                !crate::assessment::framework_checks(&result.proven, true)
                    .contains(&crate::RequiredCheck::FrameworkLegacyInfo)
            );
            assert!(result.proven.contains(&if edit < 4 {
                V::LegacyEnumeration
            } else {
                V::LegacyTypeVpn
            }));
        }
    }
    #[test]
    fn legacy_negative_controls_are_marker_scoped_and_leaks_survive_lost_cleanup() {
        use FrameworkCheck as V;
        let mut phases = legacy_phases();
        // A real VPN at the negative baseline is allowed; fixture markers are not.
        let mut real = phases[1].observation.legacy.type_info.clone();
        if let Sample::Value(Some(info)) = &mut real {
            info.fixture = false;
        }
        phases[0].observation.legacy.type_info = real;
        assert!(
            evaluate_framework(&phases, true)
                .proven
                .contains(&V::LegacyTypeVpn)
        );
        phases[2].observation.legacy.type_info = phases[1].observation.legacy.type_info.clone();
        phases[2].observation.legacy.enumeration = phases[1].observation.legacy.enumeration.clone();
        for complete in [true, false] {
            let result = evaluate_framework(if complete { &phases } else { &phases[..3] }, false);
            assert!(result.proven.is_empty());
            assert!(result.leaked.contains(&V::LegacyTypeVpn));
            assert!(result.leaked.contains(&V::LegacyEnumeration));
        }
        phases[2].acknowledgement.worker_pid += 1;
        assert!(evaluate_framework(&phases, true).leaked.is_empty());
    }
    #[test]
    fn inactive_legacy_state_with_retained_vpn_marker_is_still_a_leak() {
        let mut evidence = legacy_phases();
        if let Sample::Value(Some(info)) = &mut evidence[2].observation.legacy.type_info {
            info.fixture = true;
        }
        if let Sample::Value(infos) = &mut evidence[2].observation.legacy.enumeration {
            infos[0].fixture = true;
        }
        let result = evaluate_framework(&evidence, true);
        assert!(result.leaked.contains(&FrameworkCheck::LegacyTypeVpn));
        assert!(result.leaked.contains(&FrameworkCheck::LegacyEnumeration));
        assert!(!result.proven.contains(&FrameworkCheck::LegacyTypeVpn));
        assert!(!result.proven.contains(&FrameworkCheck::LegacyEnumeration));
    }
    #[test]
    fn repeated_or_unobserved_legacy_binder_calls_cannot_borrow_older_normalization() {
        for count in [0, 2] {
            let mut phases = legacy_phases();
            phases[2].acknowledgement.legacy.type_calls = count;
            phases[2].acknowledgement.legacy.enumeration_calls = count;
            let result = evaluate_framework(&phases, true);
            assert!(!result.proven.contains(&FrameworkCheck::LegacyTypeVpn));
            assert!(!result.proven.contains(&FrameworkCheck::LegacyEnumeration));
            assert!(
                result
                    .controls()
                    .contains(&FrameworkControlFailure::MissingPositiveControl)
            );
        }
    }
    #[test]
    fn old_ack_and_malformed_call_windows_cannot_prove_a_new_worker_query() {
        for edit in 0..5 {
            let mut phases = legacy_phases();
            match edit {
                0 => phases[2].acknowledgement.legacy.type_started_boot_ns = 899,
                1 => phases[2].acknowledgement.legacy.type_started_boot_ns = 1101,
                2 => phases[2].observation.legacy.type_window = None,
                3 => {
                    phases[2]
                        .observation
                        .legacy
                        .type_window
                        .as_mut()
                        .unwrap()
                        .finished_boot_ns = 899
                }
                _ => {
                    phases[2]
                        .observation
                        .legacy
                        .type_window
                        .as_mut()
                        .unwrap()
                        .finished_boot_ns = u64::MAX
                }
            }
            let result = evaluate_framework(&phases, true);
            assert!(
                !result.proven.contains(&FrameworkCheck::LegacyTypeVpn),
                "edit={edit}"
            );
        }
    }
    #[test]
    fn negative_legacy_windows_cannot_borrow_an_ack_from_another_invocation() {
        for phase in [0, 3] {
            for api in [0, 1] {
                for missing in [true, false] {
                    let mut phases = legacy_phases();
                    let value = &mut phases[phase];
                    match (api, missing) {
                        (0, true) => value.observation.legacy.type_window = None,
                        (0, false) => value.acknowledgement.legacy.type_started_boot_ns = 899,
                        (1, true) => value.observation.legacy.enumeration_window = None,
                        _ => value.acknowledgement.legacy.enumeration_started_boot_ns = 1899,
                    }
                    let result = evaluate_framework(&phases, true);
                    let (failed, other) = if api == 0 {
                        (
                            FrameworkCheck::LegacyTypeVpn,
                            FrameworkCheck::LegacyEnumeration,
                        )
                    } else {
                        (
                            FrameworkCheck::LegacyEnumeration,
                            FrameworkCheck::LegacyTypeVpn,
                        )
                    };
                    assert!(!result.proven.contains(&failed));
                    assert!(result.proven.contains(&other));
                    assert!(
                        result
                            .controls()
                            .contains(&FrameworkControlFailure::MissingNegativeControl)
                    );
                }
            }
        }
    }
    #[test]
    fn timed_positive_legacy_leaks_survive_an_ambiguous_duplicate_call_count() {
        let mut phases = legacy_phases();
        phases[2].acknowledgement.legacy.type_calls = 2;
        phases[2].acknowledgement.legacy.enumeration_calls = 2;
        phases[2].observation.legacy.type_info = phases[1].observation.legacy.type_info.clone();
        phases[2].observation.legacy.enumeration = phases[1].observation.legacy.enumeration.clone();
        let result = evaluate_framework(&phases, true);
        assert!(result.leaked.contains(&FrameworkCheck::LegacyTypeVpn));
        assert!(result.leaked.contains(&FrameworkCheck::LegacyEnumeration));
        assert!(!result.proven.contains(&FrameworkCheck::LegacyTypeVpn));
        assert!(!result.proven.contains(&FrameworkCheck::LegacyEnumeration));
    }
    #[test]
    fn authority_is_exact_process_boot_and_bounded_boottime() {
        let env = envelope();
        assert!(env.valid());
        assert!(env.permits(&env.boot_id, 10123, 444, 1234, 1));
        for (boot, uid, pid, start, now) in [
            (env.boot_id.as_str(), 10123, 445, 1234, 1),
            (env.boot_id.as_str(), 10123, 444, 1235, 1),
            (env.boot_id.as_str(), 10124, 444, 1234, 1),
            (env.boot_id.as_str(), 10123, 444, 1234, 25_000),
            ("other", 10123, 444, 1234, 1),
        ] {
            assert!(!env.permits(boot, uid, pid, start, now));
        }
        let mut long = env.clone();
        long.expires_boot_ms = 50_000;
        assert!(!long.permits(&long.boot_id, 10123, 444, 1234, 1));
    }
    #[test]
    fn three_real_path_proofs_do_not_satisfy_the_remaining_framework_contract() {
        let result = evaluate_framework(&phases(), true);
        assert_eq!(
            result.proven,
            vec![
                FrameworkCheck::Networks,
                FrameworkCheck::Capabilities,
                FrameworkCheck::LinkProperties
            ]
        );
        assert!(result.leaked.is_empty());
        assert_eq!(
            result.controls(),
            vec![
                FrameworkControlFailure::MissingNegativeControl,
                FrameworkControlFailure::MissingPositiveControl,
            ]
        );
        let plan = crate::DiagnosticPlan::supported(false);
        for missing in [
            crate::RequiredCheck::FrameworkCallbacks,
            crate::RequiredCheck::FrameworkPendingIntent,
            crate::RequiredCheck::FrameworkLegacyInfo,
        ] {
            assert!(plan.required.contains(&missing));
        }
    }
    #[test]
    fn missing_raw_and_clean_worker_answers_are_not_proof_without_actual_production_branch() {
        use FrameworkCheck::*;
        let mut evidence = phases();
        evidence[1].observation.networks = Sample::Value(vec![]);
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.proven, [Capabilities, LinkProperties]);
        assert!(result.leaked.is_empty());
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::MissingPositiveControl)
        );
        let mut evidence = phases();
        evidence[2].acknowledgement.capabilities_filtered = false;
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.proven, [Networks, LinkProperties]);
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::ProductionPathNotObserved)
        );
    }
    #[test]
    fn duplicate_network_handles_only_invalidate_the_list_in_the_affected_phase() {
        let valid = callback_phases();
        let mut expected = evaluate_framework(&valid, true);
        assert!(expected.proven.contains(&FrameworkCheck::Networks));
        expected
            .proven
            .retain(|&check| check != FrameworkCheck::Networks);
        for index in 0..4 {
            let mut evidence = valid.clone();
            let phase = evidence[index].envelope.phase;
            let Sample::Value(handles) = &mut evidence[index].observation.networks else {
                unreachable!()
            };
            handles.push(11);
            let mut result = evaluate_framework(&evidence, true);
            let failure = FrameworkFailure {
                scope: FrameworkFailureScope::Check(FrameworkCheck::Networks),
                phase: Some(phase),
                reason: FrameworkControlFailure::InvalidEnvelope,
            };
            assert!(result.failures.contains(&failure), "{phase:?}");
            result.failures.retain(|&f| f != failure);
            assert_eq!(result, expected, "{phase:?}");
        }
    }

    #[test]
    fn duplicate_network_handles_preserve_list_by_type_and_unrelated_leaks() {
        use FrameworkCheck::{Capabilities, Networks};
        for (handles, by_type) in [(vec![101, 102, 101], None), (vec![11, 102, 11], Some(11))] {
            let mut evidence = phases();
            let protected = &mut evidence[2].observation;
            protected.networks = Sample::Value(handles);
            protected.network_for_type = Sample::Value(by_type);
            protected.vpn_capabilities = Sample::Value(Some(caps(true)));
            let result = evaluate_framework(&evidence, true);
            assert_eq!(result.leaked, [Networks, Capabilities]);
            assert_eq!(result.proven, [FrameworkCheck::LinkProperties]);
            let interrupted = evaluate_framework(&evidence[..3], false);
            assert!(interrupted.leaked.contains(&Networks));
            assert!(interrupted.leaked.contains(&Capabilities));
        }
    }

    #[test]
    fn network_queries_require_only_their_own_controls_at_every_phase() {
        use FrameworkCheck::*;
        let queries = [Networks, Capabilities, LinkProperties];
        for check in queries {
            for index in 0..4 {
                let mut evidence = phases();
                let sample = &mut evidence[index].observation;
                match check {
                    Networks => sample.networks = Sample::Error(ProbeError::Timeout),
                    Capabilities => sample.vpn_capabilities = Sample::Error(ProbeError::Timeout),
                    LinkProperties => sample.vpn_properties = Sample::Error(ProbeError::Timeout),
                    _ => unreachable!(),
                }
                let result = evaluate_framework(&evidence, true);
                assert!(result.leaked.is_empty());
                assert_eq!(
                    result.proven,
                    queries
                        .into_iter()
                        .filter(|&c| c != check)
                        .collect::<Vec<_>>()
                );
                assert!(
                    result
                        .failures
                        .iter()
                        .any(|e| e.scope == FrameworkFailureScope::Check(check)
                            && e.phase == Some(evidence[index].envelope.phase))
                );
            }
        }
        let mut evidence = phases();
        evidence[2].observation.ordinary_properties_sha256 = Sample::Value("3".repeat(64));
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.proven, [Networks, Capabilities]);
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::OrdinaryObjectsChanged)
        );
        evidence[2].observation.vpn_capabilities = Sample::Value(Some(caps(true)));
        let result = evaluate_framework(&evidence, true);
        assert_eq!(result.proven, [Networks]);
        assert_eq!(result.leaked, [Capabilities]);
    }
    #[test]
    fn source_change_or_system_server_restart_withdraws_all_proof() {
        for change in 0..2 {
            let mut evidence = phases();
            match change {
                0 => evidence[2].acknowledgement.sources.profile_sha256 = "e".repeat(64),
                _ => evidence[2].acknowledgement.system_server_start_ticks += 1,
            }
            let result = evaluate_framework(&evidence, true);
            assert!(result.proven.is_empty());
            assert!(!result.controls().is_empty());
        }
    }
    #[test]
    fn confirmed_leaks_survive_cleanup_uncertainty() {
        let mut evidence = phases();
        evidence[2].observation.vpn_capabilities = Sample::Value(Some(caps(true)));
        let result = evaluate_framework(&evidence, false);
        assert_eq!(result.leaked, vec![FrameworkCheck::Capabilities]);
        assert!(result.proven.is_empty());
        assert!(
            result
                .controls()
                .contains(&FrameworkControlFailure::CleanupUnconfirmed)
        );
    }
    #[test]
    fn captured_protected_leaks_survive_worker_death_or_invalid_final_negative_control() {
        let mut evidence = phases();
        evidence[2].observation.vpn_capabilities = Sample::Value(Some(caps(true)));
        let partial = evaluate_framework(&evidence[..3], true);
        assert_eq!(partial.leaked, vec![FrameworkCheck::Capabilities]);
        assert!(partial.proven.is_empty());
        evidence[3].acknowledgement.worker_pid += 1;
        let invalid_final = evaluate_framework(&evidence, false);
        assert_eq!(invalid_final.leaked, partial.leaked);
        assert!(invalid_final.proven.is_empty());
    }
    #[test]
    fn old_phase_or_other_worker_evidence_cannot_be_relabelled_as_protected() {
        let mut evidence = phases();
        evidence[2].acknowledgement.generation = 1;
        assert_eq!(
            evaluate_framework(&evidence, true).controls(),
            vec![FrameworkControlFailure::InvalidEnvelope]
        );
        let mut evidence = phases();
        evidence[2].acknowledgement.worker_pid += 1;
        assert_eq!(
            evaluate_framework(&evidence, true).controls(),
            vec![FrameworkControlFailure::InvalidEnvelope]
        );
    }
}

/// Explicit desired phase makes a lost-reply retry idempotent; expiry is never extended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkWorkerPhase {
    Prepared,
    Raw,
    Protected,
    Revoked,
    Finished,
}
impl FrameworkWorkerPhase {
    pub fn authority_phase(self) -> Option<FrameworkPhase> {
        match self {
            Self::Prepared => Some(FrameworkPhase::Prepared),
            Self::Raw => Some(FrameworkPhase::Raw),
            Self::Protected => Some(FrameworkPhase::Protected),
            Self::Revoked => Some(FrameworkPhase::Revoked),
            Self::Finished => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkWorkerRequest {
    pub session: u64,
    pub core_epoch: u64,
    pub hook_sha256: String,
    pub phase: FrameworkWorkerPhase,
    pub previous: Option<FrameworkObservation>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkWorkerTask {
    pub phase: FrameworkWorkerPhase,
    pub vpn_handle: u64,
    pub ordinary_handle: u64,
    pub vpn_marker: String,
    pub ordinary_marker: String,
    pub package_visibility: Option<String>,
}
