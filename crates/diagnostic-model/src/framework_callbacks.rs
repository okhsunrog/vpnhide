//! Proof for Android NetworkCallback delivery to actual worker registrations.
use serde::{Deserialize, Serialize};

use crate::framework::{
    CapabilityFields, FrameworkControlFailure as Failure, FrameworkPhase, FrameworkPhaseEvidence,
    LinkFields,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallbackRegistration {
    Listen,
    Default,
    Request,
}

impl CallbackRegistration {
    const ALL: [Self; 3] = [Self::Listen, Self::Default, Self::Request];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackSource {
    pub registration: CallbackRegistration,
    pub ordinary_handle: u64,
    pub available_handled: bool,
    pub lost_handled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum CallbackEvent {
    Available {
        handle: u64,
    },
    Lost {
        handle: u64,
    },
    Capabilities {
        handle: u64,
        value: CapabilityFields,
    },
    Properties {
        handle: u64,
        value: LinkFields,
    },
}

impl CallbackEvent {
    fn handle(&self) -> u64 {
        match self {
            Self::Available { handle }
            | Self::Lost { handle }
            | Self::Capabilities { handle, .. }
            | Self::Properties { handle, .. } => *handle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackObservation {
    pub registration: CallbackRegistration,
    pub events: Vec<CallbackEvent>,
}

fn unique_registrations<T>(items: &[T], registration: impl Fn(&T) -> CallbackRegistration) -> bool {
    items.len() <= CallbackRegistration::ALL.len()
        && CallbackRegistration::ALL.iter().all(|expected| {
            items
                .iter()
                .filter(|item| registration(item) == *expected)
                .count()
                <= 1
        })
}

pub(crate) fn sources_bounded(items: &[CallbackSource]) -> bool {
    unique_registrations(items, |item| item.registration)
        && items.iter().all(|item| item.ordinary_handle != 0)
}

pub(crate) fn observations_bounded(items: &[CallbackObservation]) -> bool {
    unique_registrations(items, |item| item.registration)
        && items.iter().all(|item| {
            item.events.len() <= 32 && item.events.iter().all(|event| {
                event.handle() != 0
                    && !matches!(event, CallbackEvent::Properties { value, .. } if !value.bounded())
            })
        })
}

fn source(phase: &FrameworkPhaseEvidence, kind: CallbackRegistration) -> Option<&CallbackSource> {
    let identity = &phase.acknowledgement.sources;
    phase
        .acknowledgement
        .callbacks
        .iter()
        .find(|item| item.registration == kind && item.ordinary_handle == identity.ordinary_handle)
}

fn observation(
    phase: &FrameworkPhaseEvidence,
    kind: CallbackRegistration,
) -> Option<&CallbackObservation> {
    phase
        .observation
        .callbacks
        .iter()
        .find(|item| item.registration == kind)
}

impl CallbackObservation {
    fn lifecycle(&self) -> impl Iterator<Item = (u64, bool)> + '_ {
        self.events.iter().filter_map(|e| match e {
            CallbackEvent::Available { handle } => Some((*handle, false)),
            CallbackEvent::Lost { handle } => Some((*handle, true)),
            _ => None,
        })
    }

    fn exposes_vpn(&self, phase: &FrameworkPhaseEvidence) -> bool {
        let ids = &phase.acknowledgement.sources;
        let name = &phase.envelope.fixture.interface_name;
        self.events.iter().any(|e| {
            e.handle() == ids.vpn_handle
                || match e {
                    CallbackEvent::Capabilities { handle, value } => {
                        value.vpn_transport
                            || value.vpn_transport_info
                            || (*handle == ids.ordinary_handle && !value.not_vpn)
                    }
                    CallbackEvent::Properties { value, .. } => {
                        value.interface_name.as_ref() == Some(name) || value.vpn_route
                    }
                    _ => false,
                }
        })
    }

    /// Compare every delivered payload for the same test network. A later
    /// clean event cannot repair a mismatch or fill a missing callback type.
    fn matches_sync(
        &self,
        handle: u64,
        caps: Option<&CapabilityFields>,
        links: Option<&LinkFields>,
    ) -> Result<(), Failure> {
        let (Some(caps), Some(links)) = (caps, links) else {
            return Err(Failure::ProbeUnavailable);
        };
        let mut seen_caps = false;
        let mut seen_links = false;
        for event in self.events.iter().filter(|e| e.handle() == handle) {
            match event {
                CallbackEvent::Capabilities { value, .. } => {
                    if value != caps {
                        return Err(Failure::CallbackMismatch);
                    }
                    seen_caps = true;
                }
                CallbackEvent::Properties { value, .. } => {
                    if value != links {
                        return Err(Failure::CallbackMismatch);
                    }
                    seen_links = true;
                }
                _ => {}
            }
        }
        if !seen_caps || !seen_links {
            return Err(Failure::ProbeUnavailable);
        }
        Ok(())
    }

    fn ordinary(&self, phase: &FrameworkPhaseEvidence) -> Result<(), Failure> {
        let sample = &phase.observation;
        let caps = sample.ordinary_capabilities.object();
        let links = sample.ordinary_properties.object();
        self.matches_sync(phase.acknowledgement.sources.ordinary_handle, caps, links)?;
        if !caps.is_some_and(CapabilityFields::ordinary) {
            return Err(Failure::MissingCapabilityControl);
        }
        if !links.is_some_and(|v| v.ordinary(&phase.envelope.fixture)) {
            return Err(Failure::MissingRouteControl);
        }
        Ok(())
    }
}

fn raw_control(
    phase: &FrameworkPhaseEvidence,
    kind: CallbackRegistration,
) -> Option<&CallbackObservation> {
    let issued = phase.acknowledgement.sources.vpn_handle;
    let src = source(phase, kind)?;
    let obs = observation(phase, kind)?;
    let mut lifecycle = obs.lifecycle();
    (!src.available_handled && !src.lost_handled
        && obs.events.iter().any(|e| matches!(e, CallbackEvent::Capabilities{handle, value} if *handle == issued && value.vpn_transport))
        && obs.events.iter().any(|e| matches!(e, CallbackEvent::Properties{handle, value} if *handle == issued && value.interface_name.as_ref() == Some(&phase.envelope.fixture.interface_name)))
        && [(issued, false), (issued, true), (src.ordinary_handle, false)].into_iter()
            .all(|expected| lifecycle.any(|e| e == expected))
    ).then_some(obs)
}

pub(crate) fn leaked(raw: &FrameworkPhaseEvidence, protected: &FrameworkPhaseEvidence) -> bool {
    CallbackRegistration::ALL.into_iter().any(|kind| {
        raw_control(raw, kind).is_some()
            && source(protected, kind).is_some()
            && observation(protected, kind).is_some_and(|obs| obs.exposes_vpn(protected))
    })
}

pub(crate) fn evaluate(
    phases: [&FrameworkPhaseEvidence; 4],
) -> Result<(), (FrameworkPhase, Failure)> {
    let [prepared, raw, protected, revoked] = phases;
    let ids = &raw.acknowledgement.sources;
    let ordinary = ids.ordinary_handle;
    for kind in CallbackRegistration::ALL {
        let baseline =
            raw_control(raw, kind).ok_or((FrameworkPhase::Raw, Failure::MissingPositiveControl))?;
        let raw_failure = |reason| (FrameworkPhase::Raw, reason);
        let sample = &raw.observation;
        baseline
            .matches_sync(
                ids.vpn_handle,
                sample.vpn_capabilities.object(),
                sample.vpn_properties.object(),
            )
            .map_err(raw_failure)?;
        if !sample.vpn_capabilities.object().is_some_and(|c| !c.not_vpn) {
            return Err(raw_failure(Failure::MissingCapabilityControl));
        }
        if !sample.vpn_properties.object().is_some_and(|v| v.vpn_route) {
            return Err(raw_failure(Failure::MissingRouteControl));
        }
        baseline.ordinary(raw).map_err(raw_failure)?;
        let protected_failure = |reason| (FrameworkPhase::Protected, reason);
        let src =
            source(protected, kind).ok_or(protected_failure(Failure::MissingPositiveControl))?;
        if !src.available_handled || !src.lost_handled {
            return Err(protected_failure(Failure::ProductionPathNotObserved));
        }
        let obs =
            observation(protected, kind).ok_or(protected_failure(Failure::ProbeUnavailable))?;
        let physical = (ordinary, false);
        let ordinary_delivered = match kind {
            CallbackRegistration::Listen => obs.lifecycle().any(|e| e == physical),
            // AVAILABLE is rebuilt for the cover. The subsequent VPN LOST does
            // not remove that cover. The platform's duplicate is deduplicated.
            CallbackRegistration::Default | CallbackRegistration::Request => {
                obs.lifecycle().eq([physical])
            }
        };
        if obs.exposes_vpn(protected) || !ordinary_delivered {
            return Err(protected_failure(Failure::ProbeUnavailable));
        }
        obs.ordinary(protected).map_err(protected_failure)?;
        for phase in [prepared, revoked] {
            let failure = |reason| (phase.envelope.phase, reason);
            if !phase.acknowledgement.callbacks.is_empty() {
                return Err(failure(Failure::MissingNegativeControl));
            }
            let Some(obs) = observation(phase, kind).filter(|obs| !obs.events.is_empty()) else {
                return Err(failure(Failure::ProbeUnavailable));
            };
            if obs.exposes_vpn(phase) || !obs.lifecycle().any(|e| e == (ordinary, false)) {
                return Err(failure(Failure::MissingNegativeControl));
            }
        }
    }
    Ok(())
}
