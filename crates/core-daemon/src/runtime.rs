//! Identity comes from the actual projection and recipient. Never attach a
//! previous success to a new recipient just because settings have not changed.
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::MetadataExt, path::Path};
use vpnhide_activator::{PackageUidMap, PortsRuleset};
use vpnhide_core_rpc::{
    ApplyError, ApplyState, CanonicalConfig, FamilyApplyOutcome, NativeBackend, NativePolicyId,
    PhaseOutcome, PortsFamilyReport, PortsPolicyId, PortsRuntime,
};

pub(crate) fn identity(path: &Path) -> Option<(u64, u64)> {
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

pub(crate) fn native_id(
    backend: NativeBackend,
    wire: &str,
    receiver: Option<(u64, u64)>,
) -> NativePolicyId {
    NativePolicyId {
        backend,
        receiver,
        wire: Sha256::digest(wire.as_bytes()).into(),
    }
}

pub(crate) fn native_outcome(
    outcome: PhaseOutcome,
    policy: Option<NativePolicyId>,
) -> ApplyState<NativePolicyId> {
    match outcome {
        PhaseOutcome::Running => ApplyState::Applying,
        PhaseOutcome::Confirmed => policy
            .map(ApplyState::Applied)
            .unwrap_or(ApplyState::Unavailable(ApplyError::NativeUnavailable)),
        PhaseOutcome::FailedKnown => ApplyState::Failed(ApplyError::NativeRejected),
        PhaseOutcome::Unknown => ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown),
        PhaseOutcome::NotAttempted => ApplyState::Unknown,
    }
}

pub(crate) fn netd_identity() -> Option<(u64, u64)> {
    identity(Path::new("/dev/socket/netd"))
}

/// One bounded observation per writer pass. A failed or partial inventory
/// is shared too, so no recipient sees an empty target list during an outage.
#[derive(Default)]
pub(crate) struct Inventory {
    packages: std::cell::OnceCell<Result<PackageUidMap, String>>,
}

impl Inventory {
    pub fn packages(&self) -> Result<&PackageUidMap, String> {
        use std::time::{Duration, Instant};
        self.packages
            .get_or_init(|| {
                PackageUidMap::from_pm_before(Instant::now() + Duration::from_secs(5), || false)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

pub(crate) struct ProjectionFailure {
    pub reason: ApplyError,
    pub detail: String,
}

pub(crate) struct PortsProjection {
    pub rules: PortsRuleset,
    pub previous: PortsRuntime,
    pub ipv4: PortsPolicyId,
    pub ipv6: PortsPolicyId,
}
impl PortsProjection {
    pub fn resolve(candidate: &CanonicalConfig) -> Result<Self, ProjectionFailure> {
        Self::project(candidate, &Inventory::default())
    }
    pub fn project(
        candidate: &CanonicalConfig,
        inventory: &Inventory,
    ) -> Result<Self, ProjectionFailure> {
        let packages = crate::ports::resolve_uid_map(candidate, inventory).map_err(|detail| {
            ProjectionFailure {
                reason: ApplyError::PackageInventory,
                detail,
            }
        })?;
        let rules =
            crate::ports::project(candidate, &packages).map_err(|detail| ProjectionFailure {
                reason: ApplyError::Projection,
                detail,
            })?;
        Ok(Self::new(rules, netd_identity()))
    }
    fn new(rules: PortsRuleset, netd: Option<(u64, u64)>) -> Self {
        let policy = |bytes: &str| PortsPolicyId {
            rules: Sha256::digest(bytes.as_bytes()).into(),
            netd,
        };
        Self {
            previous: PortsRuntime::default(),
            ipv4: policy(&rules.ipv4),
            ipv6: policy(&rules.ipv6),
            rules,
        }
    }
    pub fn matches(&self, current: &PortsRuntime) -> bool {
        current.ipv4.matches(&self.ipv4) && current.ipv6.matches(&self.ipv6)
    }
    pub fn apply(&self) -> vpnhide_activator::PortsApplyResult {
        use vpnhide_activator::{PortsApplyResult, PortsFamily, PortsFamilyResult};
        let mut log = String::new();
        let mut family = |family: PortsFamily, current: bool| {
            if current {
                PortsFamilyResult::Confirmed
            } else {
                family.apply(&self.rules, &mut log)
            }
        };
        PortsApplyResult {
            ipv4: family(PortsFamily::Ipv4, self.previous.ipv4.matches(&self.ipv4)),
            ipv6: family(PortsFamily::Ipv6, self.previous.ipv6.matches(&self.ipv6)),
            target_count: self.rules.target_count,
            log,
        }
    }

    pub fn delivery(&self, report: &PortsFamilyReport) -> PortsRuntime {
        if self.ipv4.netd != netd_identity() {
            return PortsRuntime::both(ApplyState::Uncertain(ApplyError::ReceiverChanged));
        }
        let family = |status, policy| match status {
            FamilyApplyOutcome::Confirmed => ApplyState::Applied(policy),
            FamilyApplyOutcome::FailedKnown => ApplyState::Failed(ApplyError::FirewallRejected),
            FamilyApplyOutcome::Unknown => {
                ApplyState::Uncertain(ApplyError::FirewallOutcomeUnknown)
            }
            FamilyApplyOutcome::NotAttempted => ApplyState::Unknown,
        };
        PortsRuntime {
            ipv4: family(report.ipv4, self.ipv4),
            ipv6: family(report.ipv6, self.ipv6),
            last_attempt: None,
        }
    }
}

/// Facts needed while sampling the filesystem and firewall outside the
/// writer. Never carry the full application list or diagnostic run through I/O.
pub(crate) struct WatchInput {
    pub config_revision: u64,
    pub runtime: vpnhide_core_rpc::Runtime,
    watch_ports: bool,
}

impl crate::CoreState {
    pub(crate) fn watch_input(&self) -> Option<WatchInput> {
        self.publisher.inspect(|s| {
            if s.runtime.applying() || !s.operations_in_flight.is_empty() {
                return None;
            }
            Some(WatchInput {
                config_revision: s.config_revision,
                runtime: s.runtime.clone(),
                watch_ports: s
                    .config
                    .as_ref()
                    .is_some_and(|c| c.apps.values().any(|a| a.ports)),
            })
        })
    }
}

/// The existing backend observer samples these signals outside the writer.
/// A sample can invalidate a success, never create one.
#[derive(Default, Clone)]
pub(crate) struct RuntimeWatch {
    packages: Option<(u64, u64, i64, i64)>,
    v4: Option<(PortsPolicyId, [u8; 32])>,
    v6: Option<(PortsPolicyId, [u8; 32])>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Changes {
    pub packages: bool,
    pub ipv4: bool,
    pub ipv6: bool,
}

impl RuntimeWatch {
    pub fn sample(&mut self, snapshot: &WatchInput) -> Changes {
        self.sample_at(snapshot, Path::new("/data/system/packages.list"))
    }

    pub(crate) fn sample_at(&mut self, snapshot: &WatchInput, path: &Path) -> Changes {
        use vpnhide_activator::PortsFamily;
        let current = fs::metadata(path)
            .ok()
            .map(|m| (m.dev(), m.ino(), m.mtime(), m.mtime_nsec()));
        let packages = current.is_some() && self.packages.is_some() && current != self.packages;
        if current.is_some() {
            self.packages = current;
        }
        let mut changes = Changes {
            packages,
            ..Default::default()
        };
        if snapshot.watch_ports {
            let netd = netd_identity();
            let runtime = &snapshot.runtime.ports;
            changes.ipv4 = Self::lost(&mut self.v4, runtime.ipv4, netd, || {
                PortsFamily::Ipv4.observe()
            });
            changes.ipv6 = Self::lost(&mut self.v6, runtime.ipv6, netd, || {
                PortsFamily::Ipv6.observe()
            });
        } else {
            self.v4 = None;
            self.v6 = None;
        }
        changes
    }

    fn lost(
        previous: &mut Option<(PortsPolicyId, [u8; 32])>,
        state: ApplyState<PortsPolicyId>,
        netd: Option<(u64, u64)>,
        inspect: impl FnOnce() -> Option<Vec<u8>>,
    ) -> bool {
        let ApplyState::Applied(id) = state else {
            *previous = None;
            return false;
        };
        if id.netd != netd {
            return true;
        }
        let Some(bytes) = inspect() else {
            return false;
        };
        if bytes.is_empty() {
            return true;
        }
        let hash = Sha256::digest(&bytes).into();
        let lost = previous.is_some_and(|(old, expected)| old == id && hash != expected);
        if lost {
            *previous = None;
        } else {
            *previous = Some((id, hash));
        }
        lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_core_rpc::{AppConfig, NativeRole, Runtime};

    #[test]
    fn equal_json_cannot_hide_a_new_uid_or_receiver() {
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
        let project = |uid, receiver| {
            let map = vpnhide_activator::parse_pm_packages(&format!(
                "package:org.example.one uid:{uid}\n"
            ));
            let wire = crate::activation::project_native_wire_with_resolver(
                &cfg,
                NativeBackend::Kmod,
                &map,
            )
            .unwrap();
            let ports = PortsProjection::new(
                crate::ports::project(&cfg, &map).unwrap(),
                Some((3, receiver)),
            );
            (
                native_id(NativeBackend::Kmod, &wire, Some((4, receiver))),
                ports,
            )
        };
        let (native, ports) = project(10101, 8);
        let mut runtime = Runtime {
            native: crate::native_status::selected_fixture(NativeBackend::Kmod),
            ..Default::default()
        };
        runtime.native.receiver_mut().unwrap().policy = ApplyState::Applied(native);
        runtime.ports = PortsRuntime {
            ipv4: ApplyState::Applied(ports.ipv4),
            ipv6: ApplyState::Applied(ports.ipv6),
            last_attempt: None,
        };
        assert!(ports.matches(&runtime.ports));
        for (uid, receiver) in [(10102, 8), (10101, 9)] {
            let (next, projected) = project(uid, receiver);
            assert!(!runtime.native.policy().matches(&next));
            assert!(!projected.matches(&runtime.ports));
        }
        let restarted = Runtime::default();
        assert!(!ports.matches(&restarted.ports));
        assert!(!restarted.native.policy().matches(&native));
    }

    #[test]
    fn chain_changes_invalidate_only_the_matching_receiver() {
        let mut last = None;
        let id = PortsPolicyId {
            rules: [7; 32],
            netd: Some((1, 2)),
        };
        let mut sample =
            |observed| RuntimeWatch::lost(&mut last, ApplyState::Applied(id), id.netd, || observed);
        assert!(!sample(Some(vec![1])));
        assert!(!sample(None));
        assert!(!sample(Some(vec![1])));
        assert!(sample(Some(vec![2])));
        assert!(sample(Some(vec![])));
        assert!(RuntimeWatch::lost(
            &mut last,
            ApplyState::Applied(id),
            Some((1, 3)),
            || panic!("netd replaced")
        ));
    }
}
