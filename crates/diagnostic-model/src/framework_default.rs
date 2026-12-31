//! The modern handle and legacy active info describe the same controlled pair.
//! A disconnected VPN entry is normal in a type lookup, never as the active Wi-Fi.
use serde::{Deserialize, Serialize};

use crate::{
    ProbeError, Sample,
    framework::{CapabilityFields, FrameworkControlFailure as Failure, FrameworkPhaseEvidence},
    framework_legacy::{LegacyCallWindow, LegacyNetworkInfo},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveNetworkSource {
    pub calls: u32,
    pub started_boot_ns: u64,
    pub original_handle: Option<u64>,
    pub replaced: bool,
    pub info_source: bool,
}

impl ActiveNetworkSource {
    pub(crate) fn bounded(&self) -> bool {
        self.calls <= 2 && self.original_handle != Some(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveNetworkObservation {
    pub window: Option<LegacyCallWindow>,
    pub handle: Sample<Option<u64>>,
    pub capabilities: Sample<Option<CapabilityFields>>,
    pub info: Sample<Option<LegacyNetworkInfo>>,
}

impl ActiveNetworkObservation {
    pub(crate) fn bounded(&self) -> bool {
        self.window.as_ref().is_none_or(LegacyCallWindow::bounded)
            && self.handle.value() != Some(&Some(0))
            && self.info.object().is_none_or(LegacyNetworkInfo::bounded)
    }

    pub fn unavailable() -> Self {
        Self {
            window: None,
            handle: Sample::Error(ProbeError::Unsupported),
            capabilities: Sample::Error(ProbeError::Unsupported),
            info: Sample::Error(ProbeError::Unsupported),
        }
    }
}

fn same_call(phase: &FrameworkPhaseEvidence) -> bool {
    phase
        .observation
        .active_network
        .window
        .as_ref()
        .is_some_and(|window| window.contains(phase.acknowledgement.active_network.started_boot_ns))
}

fn source_handle(phase: &FrameworkPhaseEvidence) -> Option<u64> {
    let ack = &phase.acknowledgement;
    let handle = ack.active_network.original_handle?;
    (ack.active_network.calls > 0 && same_call(phase) && handle != ack.sources.vpn_handle)
        .then_some(handle)
}

fn handle(phase: &FrameworkPhaseEvidence) -> Option<u64> {
    phase
        .observation
        .active_network
        .handle
        .value()
        .copied()
        .flatten()
}

fn caps(phase: &FrameworkPhaseEvidence) -> Option<&CapabilityFields> {
    phase.observation.active_network.capabilities.object()
}

fn info(phase: &FrameworkPhaseEvidence) -> Option<&LegacyNetworkInfo> {
    phase.observation.active_network.info.object()
}

fn vpn_info_control(raw: &FrameworkPhaseEvidence, protected: &FrameworkPhaseEvidence) -> bool {
    raw.acknowledgement.active_network.info_source
        && protected.acknowledgement.active_network.info_source
        && info(raw).is_some_and(LegacyNetworkInfo::positive)
}

fn ordinary_info(phase: &FrameworkPhaseEvidence) -> bool {
    info(phase).is_some_and(|v| {
        v.network_type == 1 // The ordinary fixture is Wi-Fi, even offline.
            && v.state == "CONNECTED"
            && v.detailed_state == "CONNECTED"
            && !v.fixture
    })
}

pub(crate) fn leaked(raw: &FrameworkPhaseEvidence, protected: &FrameworkPhaseEvidence) -> bool {
    if vpn_info_control(raw, protected)
        && info(protected).is_some_and(|v| v.network_type == 17 || v.fixture)
    {
        return true;
    }
    let source = &raw.acknowledgement.sources;
    source_handle(raw).is_some()
        && source_handle(protected).is_some()
        && handle(raw) == Some(source.vpn_handle)
        && (handle(protected) == Some(source.vpn_handle)
            || (handle(protected) == Some(source.ordinary_handle)
                && caps(raw).is_some_and(|c| c.vpn_transport && !c.not_vpn)
                && caps(protected).is_some_and(CapabilityFields::exposes_vpn)))
}

pub(crate) fn evaluate(phases: [&FrameworkPhaseEvidence; 4]) -> Result<(), Failure> {
    let [prepared, raw, protected, revoked] = phases;
    let issued = raw.acknowledgement.sources.vpn_handle;
    let quiet = |phase: &FrameworkPhaseEvidence| {
        let source = &phase.acknowledgement.active_network;
        source.calls == 1
            && same_call(phase)
            && source.original_handle.is_none()
            && !source.replaced
            && !source.info_source
            && caps(phase).is_some_and(CapabilityFields::ordinary)
            && ordinary_info(phase)
    };
    if !quiet(prepared) || !quiet(revoked) {
        return Err(Failure::MissingNegativeControl);
    }
    let original = source_handle(raw).ok_or(Failure::MissingPositiveControl)?;
    if [raw, protected]
        .iter()
        .any(|phase| phase.acknowledgement.active_network.calls != 1)
        || raw.acknowledgement.active_network.replaced
        || handle(raw) != Some(issued)
        || !caps(raw).is_some_and(|c| c.vpn_transport && !c.not_vpn)
        || !vpn_info_control(raw, protected)
        || source_handle(protected).is_none()
    {
        return Err(Failure::MissingPositiveControl);
    }
    // The platform may route this UID through a real VPN. The two quiet calls
    // observe the normal filtered reply, which can have a different handle.
    let fixture_ordinary = raw.acknowledgement.sources.ordinary_handle;
    let expected = handle(prepared)
        .filter(|&handle| {
            handle != issued && (handle == fixture_ordinary) == (original == fixture_ordinary)
        })
        .ok_or(Failure::MissingNegativeControl)?;
    if handle(revoked) != Some(expected) || source_handle(protected) != Some(original) {
        return Err(Failure::OrdinaryObjectsChanged);
    }
    if !protected.acknowledgement.active_network.replaced {
        return Err(Failure::ProductionPathNotObserved);
    }
    if handle(protected) != Some(expected) || caps(protected).is_none() || info(protected).is_none()
    {
        return Err(Failure::ProbeUnavailable);
    }
    if !caps(protected).is_some_and(CapabilityFields::ordinary) || !ordinary_info(protected) {
        return Err(Failure::ActiveNetworkMismatch);
    }
    Ok(())
}
