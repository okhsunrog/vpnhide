//! Only the APK uses this adapter. system_server consumes materialized app roles.
use std::collections::HashMap;
use vpnhide_core_rpc as rpc;

// UniFFI generates exhaustive bindings for the domain enums themselves.
pub type CoreAutomaticRole = rpc::AutomaticRole;
pub type CoreExistingApps = rpc::ExistingApps;

#[uniffi::remote(Enum)]
pub enum CoreAutomaticRole {
    Java,
    Native,
    AppHiding,
    Ports,
}

#[uniffi::remote(Enum)]
pub enum CoreExistingApps {
    Keep,
    Include,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreRussianAppRule {
    pub roles: Vec<CoreAutomaticRole>,
    pub excluded: HashMap<String, Vec<CoreAutomaticRole>>,
}

impl From<rpc::RussianAppRule> for CoreRussianAppRule {
    fn from(value: rpc::RussianAppRule) -> Self {
        Self {
            roles: value.roles.into_iter().collect(),
            excluded: value
                .excluded
                .into_iter()
                .map(|(pkg, roles)| (pkg, roles.into_iter().collect()))
                .collect(),
        }
    }
}

impl From<CoreRussianAppRule> for rpc::RussianAppRule {
    fn from(value: CoreRussianAppRule) -> Self {
        Self {
            roles: value.roles.into_iter().collect(),
            excluded: value
                .excluded
                .into_iter()
                .map(|(pkg, roles)| (pkg, roles.into_iter().collect()))
                .collect(),
        }
    }
}

/// One call per list, including during search. The picker and Core share the matcher.
#[uniffi::export]
pub fn match_russian_apps(packages: Vec<String>) -> Vec<String> {
    packages
        .into_iter()
        .filter(|pkg| rpc::automatic_apps::is_russian_app(pkg))
        .collect()
}
