//! Identity comes from the actual projection and recipient. Never attach a
//! previous success to a new recipient just because settings have not changed.
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use vpnhide_activator::{PackageUidMap, PortsRuleset};
use vpnhide_core_rpc::{
    ApplyError, ApplyState, CanonicalConfig, FamilyApplyOutcome, NativeBackend, NativePolicyId,
    PortsFamilyReport, PortsPolicyId, PortsRuntime,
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

pub(crate) fn receiver(backend: NativeBackend, ctl: Option<&Path>) -> Option<(u64, u64)> {
    match backend {
        NativeBackend::Builtin | NativeBackend::Kmod => ctl.and_then(identity),
        NativeBackend::Kpm | NativeBackend::Zygisk => None,
    }
}

pub(crate) fn netd_identity() -> Option<(u64, u64)> {
    identity(Path::new("/dev/socket/netd"))
}

/// Only roles used by the native and firewall projectors cross this boundary.
/// Ignore dormant overrides exactly as the schema-1 writer does.
pub(crate) fn projection_input(
    config: &CanonicalConfig,
) -> Result<vpnhide_activator::CanonicalConfig, String> {
    use vpnhide_activator as act;
    use vpnhide_core_rpc::PortProtocol;
    let apps = config
        .apps
        .iter()
        .filter(|(_, app)| app.native.enabled || app.ports)
        .map(|(pkg, app)| {
            let native = if app.native.enabled {
                act::NativeSelection::Detailed(act::NativeSelectionDetail {
                    enabled: true,
                    kernel: app.native.kernel.clone(),
                    zygisk: app.native.zygisk.clone(),
                })
            } else {
                act::NativeSelection::default()
            };
            let port_policy =
                app.port_policy
                    .as_ref()
                    .filter(|_| app.ports)
                    .map(|p| act::PortPolicy {
                        mode: Some(p.mode.clone()),
                        preset: p.preset.clone().filter(|s| !s.is_empty()),
                        rules: p
                            .rules
                            .iter()
                            .map(|rule| act::PortRule {
                                protocol: match rule.protocol {
                                    PortProtocol::Both => act::PortProtocol::Both,
                                    PortProtocol::Tcp => act::PortProtocol::Tcp,
                                    PortProtocol::Udp => act::PortProtocol::Udp,
                                },
                                start: rule.start,
                                end: (rule.end != rule.start).then_some(rule.end),
                            })
                            .collect(),
                    });
            (
                pkg.clone(),
                act::AppConfig {
                    native,
                    ports: app.ports,
                    port_policy,
                    ..Default::default()
                },
            )
        })
        .collect();
    let input = act::CanonicalConfig {
        version: config.version,
        debug: config.debug,
        apps,
        settings: act::Settings {
            optional_features: config.settings.optional_features.clone(),
            ..Default::default()
        },
    };
    act::validate_projection(&input).map_err(|e| e.to_string())?;
    Ok(input)
}

/// Borrow one candidate per writer pass. All recipients share the same
/// validated projection and the same bounded PackageManager observation.
pub(crate) struct ProjectionInputs<'a> {
    candidate: &'a CanonicalConfig,
    policy: std::cell::OnceCell<Result<vpnhide_activator::CanonicalConfig, String>>,
    packages: std::cell::OnceCell<Result<Cow<'a, PackageUidMap>, String>>,
}

impl<'a> ProjectionInputs<'a> {
    pub fn new(candidate: &'a CanonicalConfig) -> Self {
        Self {
            candidate,
            policy: Default::default(),
            packages: Default::default(),
        }
    }

    pub fn policy(&self) -> Result<&vpnhide_activator::CanonicalConfig, String> {
        self.policy
            .get_or_init(|| projection_input(self.candidate))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn has_ports_targets(&self) -> bool {
        self.candidate.apps.values().any(|app| app.ports)
    }

    pub fn packages(&self) -> Result<&PackageUidMap, String> {
        self.packages
            .get_or_init(|| Self::read_packages().map(Cow::Owned))
            .as_deref()
            .map_err(Clone::clone)
    }

    pub fn read_packages() -> Result<PackageUidMap, String> {
        use std::time::{Duration, Instant};
        PackageUidMap::from_pm_before(Instant::now() + Duration::from_secs(5), || false)
            .map_err(|error| error.to_string())
    }

    pub fn with_inventory(self, inventory: Option<&'a Result<PackageUidMap, String>>) -> Self {
        if let Some(inventory) = inventory {
            let packages = inventory.as_ref().map(Cow::Borrowed).map_err(Clone::clone);
            self.packages.set(packages).expect("new projection");
        }
        self
    }
}

pub(crate) struct PortsProjection {
    pub rules: PortsRuleset,
    pub previous: PortsRuntime,
    pub ipv4: PortsPolicyId,
    pub ipv6: PortsPolicyId,
}
impl PortsProjection {
    pub fn resolve(candidate: &CanonicalConfig) -> Result<Self, ApplyError> {
        Self::project(&ProjectionInputs::new(candidate))
    }
    pub fn project(inputs: &ProjectionInputs<'_>) -> Result<Self, ApplyError> {
        let packages =
            crate::ports::resolve_uid_map(inputs).map_err(|_| ApplyError::PackageInventory)?;
        let rules = crate::ports::project(inputs, &packages).map_err(|_| ApplyError::Projection)?;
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
    pub watch_ports: bool,
    pub automatic_apps: bool,
}

pub(crate) const PACKAGES_LIST: &str = "/data/system/packages.list";

pub(crate) fn watch_automatic_apps(s: &vpnhide_core_rpc::StateSnapshot) -> bool {
    s.config
        .as_ref()
        .is_some_and(|c| !c.settings.russian_apps.roles.is_empty())
        && !(s.runtime.native.selected().is_none()
            && s.runtime.native.policy() == ApplyState::Unavailable(ApplyError::PackageInventory))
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
                automatic_apps: watch_automatic_apps(s),
                watch_ports: s
                    .config
                    .as_ref()
                    .is_some_and(|c| c.apps.values().any(|a| a.ports)),
            })
        })
    }
}

/// Installing an existing package in another profile can leave the global
/// list untouched. Android replaces that user's package-restrictions.xml
/// instead. Its metadata only wakes a fresh, complete PackageManager read.
pub(crate) fn package_files(list: &Path) -> Vec<PathBuf> {
    let mut files = vec![list.to_owned()];
    if let Some(system) = list.parent()
        && let Ok(users) = fs::read_dir(system.join("users"))
    {
        for user in users.flatten() {
            if user
                .file_name()
                .to_str()
                .is_some_and(|s| s.parse::<u32>().is_ok())
                && user.file_type().is_ok_and(|t| t.is_dir())
            {
                files.push(user.path().join("package-restrictions.xml"));
            }
        }
    }
    files
}

/// The existing backend observer samples these signals outside the writer.
/// A sample can invalidate a success, never create one.
#[derive(Default, Clone)]
pub(crate) struct RuntimeWatch {
    packages: BTreeMap<PathBuf, (u64, u64, i64, i64)>,
    automatic_revision: Option<u64>,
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
        self.sample_at(snapshot, Path::new(PACKAGES_LIST))
    }

    pub(crate) fn sample_at(&mut self, snapshot: &WatchInput, path: &Path) -> Changes {
        use vpnhide_activator::PortsFamily;
        let current: BTreeMap<_, _> = package_files(path)
            .into_iter()
            .filter_map(|file| {
                let m = fs::metadata(&file).ok()?;
                Some((file, (m.dev(), m.ino(), m.mtime(), m.mtime_nsec())))
            })
            .collect();
        // A new rule, import or freed UID slot can also change the selection
        // while the list stays still. Re-evaluate once after process restart.
        let revision = snapshot.automatic_apps.then_some(snapshot.config_revision);
        let packages =
            (!current.is_empty() && !self.packages.is_empty() && current != self.packages)
                || (revision.is_some() && self.automatic_revision != revision);
        self.automatic_revision = revision;
        if !current.is_empty() {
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
    fn package_inventory_is_ready_before_installing_the_apk() {
        let Some(dir) = crate::ports::isolated_fixture(false) else {
            return;
        };
        crate::ports::tests::stub_package_manager(&dir);
        let dump = dir.join("uids");
        let config = CanonicalConfig::default();
        let observe = || ProjectionInputs::new(&config).packages().cloned();
        let system = "package:android uid:1000\npackage:com.example.target uid:10142\n";
        fs::write(&dump, system).unwrap();
        let initial = observe().unwrap();
        assert_eq!(initial, PackageUidMap::from_pm().unwrap());
        assert_eq!(initial.packages()["com.example.target"], [10142]);
        assert!(!initial.packages().contains_key("dev.okhsunrog.vpnhide"));
        fs::write(
            &dump,
            format!("{system}package:dev.okhsunrog.vpnhide uid:10153\n"),
        )
        .unwrap();
        let after = observe().unwrap();
        assert_eq!(after.packages()["dev.okhsunrog.vpnhide"], [10153]);
        for bad in [
            "",
            "package:android.extra uid:10135\n",
            "package:android uid:101000\n",
        ] {
            fs::write(&dump, bad).unwrap();
            assert!(observe().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn typed_projection_matches_schema_one_for_every_recipient() {
        use vpnhide_activator as act;
        use vpnhide_core_rpc::{PortPolicy, PortProtocol, PortRule};
        let raw = include_str!("../../../testdata/storage_config_v1.json");
        let mut cfg = vpnhide_core_rpc::canonical::parse_import(raw).unwrap();
        let packages = act::parse_pm_packages(
            "package:com.example.bank uid:10234,110234\npackage:org.example.proxy uid:10234,10235\npackage:dev.okhsunrog.vpnhide uid:10123,110123\n",
        );
        let compare = |cfg: &CanonicalConfig| {
            let old = act::parse_canonical(&crate::config_file::to_json_string(cfg)).unwrap();
            let inputs = ProjectionInputs::new(cfg);
            let typed = inputs.policy().unwrap();
            assert!(std::ptr::eq(typed, inputs.policy().unwrap()));
            for backend in [
                NativeBackend::Builtin,
                NativeBackend::Kmod,
                NativeBackend::Kpm,
                NativeBackend::Zygisk,
            ] {
                assert_eq!(
                    act::has_native_targets(typed, backend),
                    act::has_native_targets(&old, backend)
                );
                let wire = |c| act::project_native_with_resolver_for_family(c, &packages, backend);
                assert_eq!(wire(typed), wire(&old), "{backend:?}");
            }
            assert_eq!(
                crate::ports::project(&inputs, &packages).unwrap(),
                act::project_ports_with_resolver(&old, &packages)
            );
        };
        compare(&cfg);
        cfg.settings
            .optional_features
            .insert(act::OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS.into());
        let proxy = cfg.apps.get_mut("org.example.proxy").unwrap();
        proxy.native.zygisk = Some(vec!["zygisk_getifaddrs".into()]);
        proxy.port_policy = Some(PortPolicy {
            mode: "custom".into(),
            preset: None,
            rules: [PortProtocol::Tcp, PortProtocol::Udp, PortProtocol::Both]
                .into_iter()
                .map(|protocol| PortRule {
                    protocol,
                    start: 1080,
                    end: if protocol == PortProtocol::Both {
                        1080
                    } else {
                        1090
                    },
                })
                .collect(),
        });
        compare(&cfg);
        cfg.apps.get_mut("com.example.bank").unwrap().ports = true;
        compare(&cfg);
        let bank = cfg.apps.get_mut("com.example.bank").unwrap();
        bank.native.enabled = false;
        bank.native.kernel = Some(vec!["dev_ioctl".into()]);
        compare(&cfg);
        let invalid = |cfg: &CanonicalConfig| {
            let old = act::parse_canonical(&crate::config_file::to_json_string(cfg)).unwrap_err();
            assert_eq!(projection_input(cfg).unwrap_err(), old.to_string());
            assert!(crate::ports::project(&ProjectionInputs::new(cfg), &packages).is_err());
            assert!(
                crate::activation::project_native_wire_with_resolver(
                    cfg,
                    NativeBackend::Kmod,
                    &packages
                )
                .is_err()
            );
        };
        for start in [0, 1091] {
            cfg.apps
                .get_mut("org.example.proxy")
                .unwrap()
                .port_policy
                .as_mut()
                .unwrap()
                .rules[0]
                .start = start;
            invalid(&cfg);
        }
        cfg.apps
            .get_mut("org.example.proxy")
            .unwrap()
            .port_policy
            .as_mut()
            .unwrap()
            .rules
            .clear();
        invalid(&cfg);
        cfg.apps.get_mut("org.example.proxy").unwrap().ports = false;
        compare(&cfg);
        cfg.version = 2;
        invalid(&cfg);
    }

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
                crate::ports::project(&ProjectionInputs::new(&cfg), &map).unwrap(),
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
