use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use vpnhide_protocol::format_config;
use vpnhide_protocol::hook_ids::Hook;

use crate::ports::build_ports_ruleset;
use crate::{NO_DEFAULT_MASK, PORTS_CHAIN4, PORTS_CHAIN6, Result, has_native_targets, is_app_uid};

pub const OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS: &str = Hook::FilesystemIfacePaths.name();

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalConfig {
    #[serde(default = "schema_version")]
    pub version: u32,
    #[serde(default)]
    pub debug: bool,
    #[serde(default)]
    pub apps: BTreeMap<String, AppConfig>,
    #[serde(default)]
    pub settings: Settings,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub remember_superkey: bool,
    #[serde(default)]
    pub optional_features: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    // `java` selects LSPosed (system_server) hooks and is owned entirely by the
    // LSPosed self-read path; the native activator never inspects it. It must
    // still *parse*: the app writes it as a bool (all / none) or — for a
    // per-hook Java selection — a JSON array of hook names, the same shape as
    // `native`. Accept both so a partial Java selection never breaks the native
    // config read (a bool-only field would error on the array form).
    #[serde(default, deserialize_with = "de_bool_or_hook_list")]
    pub java: bool,
    #[serde(default)]
    pub native: NativeSelection,
    #[serde(default)]
    pub app_hiding: bool,
    #[serde(default)]
    pub ports: bool,
    #[serde(default)]
    pub port_policy: Option<PortPolicy>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PortPolicy {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub rules: Vec<PortRule>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub struct PortRule {
    pub start: u16,
    #[serde(default)]
    pub end: Option<u16>,
    #[serde(default = "default_port_protocol")]
    pub protocol: PortProtocol,
}

#[derive(Debug)]
pub struct PortsActivationReport {
    pub target_count: usize,
    pub log: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum PortProtocol {
    Both,
    Tcp,
    Udp,
}

impl PortRule {
    pub(crate) fn end_port(self) -> u16 {
        self.end.unwrap_or(self.start)
    }

    pub(crate) fn normalized(self) -> Self {
        if self.end_port() == self.start {
            Self { end: None, ..self }
        } else {
            self
        }
    }
}

fn default_port_protocol() -> PortProtocol {
    PortProtocol::Both
}

pub use vpnhide_native_policy::{
    CapacityPackage, NativeCapacityExceeded, NativeHookFamily, NativeSelection,
    NativeSelectionDetail,
};

fn schema_version() -> u32 {
    1
}

/// Deserialize a hook-role field that the app writes as either a bool (all /
/// none) or a JSON array of hook names (partial selection), collapsing it to
/// "is this role enabled". Used for `java`, which the native activator parses
/// but does not act on — the LSPosed self-read path owns Java hook selection.
fn de_bool_or_hook_list<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrHookList {
        Bool(bool),
        Hooks(Vec<String>),
    }
    Ok(match BoolOrHookList::deserialize(deserializer)? {
        BoolOrHookList::Bool(enabled) => enabled,
        BoolOrHookList::Hooks(hooks) => !hooks.is_empty(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageUidMap {
    packages: BTreeMap<String, Vec<u32>>,
}

impl PackageUidMap {
    /// The platform package is present before the UI is installed. Keep
    /// accepting the app itself on devices where the platform row is hidden.
    pub(crate) fn owner_ready(&self) -> bool {
        self.owner_uid("android").is_some() || self.owner_uid(crate::APP_PACKAGE).is_some()
    }

    /// The diagnostic service runs in Android user 0, even when the same
    /// package is also installed in a secondary profile.
    pub fn owner_uid(&self, name: &str) -> Option<u32> {
        self.uids_for(name)
            .iter()
            .copied()
            .find(|uid| *uid < crate::PER_USER_RANGE)
    }

    pub fn packages(&self) -> &BTreeMap<String, Vec<u32>> {
        &self.packages
    }

    /// One observation. Only the boot thread may wait for Android to become ready.
    pub fn from_pm() -> Result<Self> {
        Self::inventory(|args| {
            let output = crate::output_with_timeout(
                crate::package_command().args(args),
                crate::CHILD_COMMAND_TIMEOUT,
            )?;
            if !output.status.success() {
                return Err(format!("cmd package exited with {}", output.status).into());
            }
            Ok(String::from_utf8(output.stdout)?)
        })
    }

    /// One complete multi-user observation with an aggregate request budget.
    /// No boot-readiness wait belongs on an interactive preparation path.
    pub fn from_pm_before(
        deadline: std::time::Instant,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self> {
        Self::inventory(|args| {
            if cancelled() {
                return Err("PackageManager observation cancelled".into());
            }
            let remaining = deadline
                .checked_duration_since(std::time::Instant::now())
                .ok_or("PackageManager observation deadline")?;
            let mut command = crate::package_command();
            command.args(args);
            let captured = crate::capture_command(
                &mut command,
                None,
                remaining.min(std::time::Duration::from_secs(2)),
                4 * 1024 * 1024,
            )?;
            if cancelled()
                || captured.timed_out
                || captured.truncated
                || !captured.output.status.success()
            {
                return Err("PackageManager inventory incomplete".into());
            }
            Ok(String::from_utf8(captured.output.stdout)?)
        })
    }

    fn inventory(run: impl Fn(&[&str]) -> Result<String>) -> Result<Self> {
        let users = parse_pm_user_ids(
            &run(&["list", "users"]).map_err(|e| format!("listing Android users: {e}"))?,
        );
        if users.is_empty() || users.len() > 128 || !users.contains(&0) {
            return Err("PackageManager user inventory incomplete".into());
        }
        let mut packages = BTreeMap::new();
        for user in users {
            let text = run(&["list", "packages", "-U", "--user", &user.to_string()])
                .map_err(|e| format!("listing packages for user {user}: {e}"))?;
            let parsed = parse_pm_packages(&text);
            if parsed.packages.is_empty()
                || parsed
                    .packages
                    .values()
                    .flatten()
                    .any(|uid| uid / crate::PER_USER_RANGE != user)
                || (user == 0 && !parsed.owner_ready())
            {
                return Err("PackageManager profile inventory incomplete".into());
            }
            merge_pm_packages(&mut packages, parsed);
        }
        Ok(Self { packages })
    }

    pub(crate) fn uids_for(&self, package: &str) -> &[u32] {
        self.packages.get(package).map(Vec::as_slice).unwrap_or(&[])
    }
}

pub fn parse_pm_packages(output: &str) -> PackageUidMap {
    PackageUidMap {
        // A rejected oversized observation cannot authorize any UID. Production
        // readiness validates the owner and per-profile coverage.
        packages: vpnhide_native_policy::package_inventory::parse_uid_map(output)
            .unwrap_or_default(),
    }
}

pub fn parse_pm_user_ids(output: &str) -> Vec<u32> {
    let mut users = output
        .lines()
        .filter_map(|line| {
            let after_prefix = line.split_once("UserInfo{")?.1;
            after_prefix.split_once(':')?.0.trim().parse::<u32>().ok()
        })
        .collect::<Vec<_>>();
    users.sort_unstable();
    users.dedup();
    users
}

fn merge_pm_packages(destination: &mut BTreeMap<String, Vec<u32>>, source: PackageUidMap) {
    for (package, uids) in source.packages {
        let existing = destination.entry(package).or_default();
        existing.extend(uids);
        existing.sort_unstable();
        existing.dedup();
    }
}

pub fn parse_canonical(json: &str) -> Result<CanonicalConfig> {
    let cfg: CanonicalConfig = serde_json::from_str(json)?;
    validate_projection(&cfg)?;
    Ok(cfg)
}

/// Check the same version and explicit ranges for disk and typed inputs.
pub fn validate_projection(cfg: &CanonicalConfig) -> Result<()> {
    if cfg.version > schema_version() {
        return Err(format!("unsupported vpnhide config version {}", cfg.version).into());
    }
    for (pkg, app) in &cfg.apps {
        let Some(policy) = &app.port_policy else {
            continue;
        };
        if policy.rules.is_empty() {
            return Err(format!("{pkg}: portPolicy.rules must not be empty").into());
        }
        for rule in &policy.rules {
            let end = rule.end_port();
            if rule.start == 0 || end == 0 {
                return Err(format!("{pkg}: port ranges must be within 1..65535").into());
            }
            if rule.start > end {
                return Err(format!("{pkg}: port range start must not exceed end").into());
            }
        }
    }
    Ok(())
}

/// Resolve live package IDs only when the selected family needs them.
pub fn project_native_from_config(
    cfg: &CanonicalConfig,
    family: NativeHookFamily,
) -> Result<String> {
    if !has_native_targets(cfg, family) {
        return Ok(format_config(cfg.debug, NO_DEFAULT_MASK, &[]));
    }
    let resolver = PackageUidMap::from_pm()?;
    Ok(project_native_with_resolver_for_family(
        cfg, &resolver, family,
    )?)
}

/// Use the same pure projector that the app's local preview links.
#[cfg(test)]
pub(crate) fn native_target_set(
    cfg: &CanonicalConfig,
    resolver: &PackageUidMap,
    family: NativeHookFamily,
) -> BTreeMap<u32, (vpnhide_native_policy::HookSet, BTreeSet<String>)> {
    vpnhide_native_policy::native_target_set(
        cfg.apps.iter().map(|(package, app)| (package, &app.native)),
        &resolver.packages,
        family,
        cfg.settings
            .optional_features
            .contains(OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS),
    )
}

pub fn project_native_with_resolver_for_family(
    cfg: &CanonicalConfig,
    resolver: &PackageUidMap,
    family: NativeHookFamily,
) -> std::result::Result<String, NativeCapacityExceeded> {
    vpnhide_native_policy::project_native(
        cfg.debug,
        cfg.apps.iter().map(|(package, app)| (package, &app.native)),
        &resolver.packages,
        family,
        cfg.settings
            .optional_features
            .contains(OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS),
    )
}

pub fn project_native_with_resolver(
    cfg: &CanonicalConfig,
    resolver: &PackageUidMap,
) -> std::result::Result<String, NativeCapacityExceeded> {
    project_native_with_resolver_for_family(cfg, resolver, NativeHookFamily::Kpm)
}

/// A pending installation may still fit a different family. Report the
/// smallest overflow only if every possible recipient rejects these UIDs.
pub fn unavoidable_native_overflow(
    cfg: &CanonicalConfig,
    resolver: &PackageUidMap,
    selected: Option<NativeHookFamily>,
) -> Option<NativeCapacityExceeded> {
    let families = match &selected {
        Some(backend) => std::slice::from_ref(backend),
        None => &NativeHookFamily::ALL,
    };
    let mut smallest: Option<NativeCapacityExceeded> = None;
    for &family in families {
        let overflow = project_native_with_resolver_for_family(cfg, resolver, family).err()?;
        if smallest
            .as_ref()
            .is_none_or(|old| overflow.total < old.total)
        {
            smallest = Some(overflow);
        }
    }
    smallest
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortsRuleset {
    pub ipv4: String,
    pub ipv6: String,
    pub target_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PortUidPolicy {
    pub(crate) all_ports: bool,
    pub(crate) rules: BTreeSet<PortRule>,
}

impl PortUidPolicy {
    fn merge_app(&mut self, app: &AppConfig) {
        if self.all_ports {
            return;
        }
        let Some(policy) = &app.port_policy else {
            self.all_ports = true;
            self.rules.clear();
            return;
        };
        self.rules
            .extend(policy.rules.iter().copied().map(PortRule::normalized));
    }
}

pub fn project_ports_with_resolver(
    cfg: &CanonicalConfig,
    resolver: &PackageUidMap,
) -> PortsRuleset {
    let mut targets = BTreeMap::<u32, PortUidPolicy>::new();
    for (pkg, app) in &cfg.apps {
        if !app.ports {
            continue;
        }
        for uid in resolver.uids_for(pkg) {
            if is_app_uid(*uid) {
                targets.entry(*uid).or_default().merge_app(app);
            }
        }
    }
    PortsRuleset {
        // Match the whole IPv4 loopback block, not just 127.0.0.1: a localhost
        // proxy/VPN daemon bound to the wildcard 0.0.0.0 (the common allow-lan /
        // TUN config for Clash, sing-box, V2Ray) is reachable on every 127.x.x.x
        // alias, so an observer could `connect(127.0.0.2:port)` and still get a
        // handshake — a positive fingerprint — if only 127.0.0.1 were rejected.
        // (::1 already is the entire IPv6 loopback.)
        ipv4: build_ports_ruleset(
            PORTS_CHAIN4,
            "127.0.0.0/8",
            "icmp-port-unreachable",
            &targets,
        ),
        ipv6: build_ports_ruleset(PORTS_CHAIN6, "::1", "icmp6-port-unreachable", &targets),
        target_count: targets.len(),
    }
}
