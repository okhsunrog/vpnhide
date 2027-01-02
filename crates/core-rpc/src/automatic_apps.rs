//! Opt-in additions to the ordinary target list. Existing choices and hook
//! overrides survive both a rescan and turning off the rule.
use crate::{AppConfig, CanonicalConfig, ConfigAppField};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Keep the released picker semantics: case-sensitive package prefixes.
/// Never use labels (international apps often have Russian translations).
const PREFIXES: &[&str] = &[
    "ru.",
    "air.ru.samis.Pribyvalka63",
    "bz.epn",
    "club.chizhik",
    "com.alfabank",
    "com.allgoritm.youla",
    "com.apegroup.mcdonaldsrussia",
    "com.apteka.sklad",
    "com.avito",
    "com.cardsmobile",
    "com.consultantplus",
    "com.dartit",
    "com.deliveryclub",
    "com.drivee.taxi",
    "com.drweb",
    "com.edadeal",
    "com.ertelecom",
    "com.FoodSoul",
    "com.greenatom",
    "com.hintsolutions.donor",
    "com.idamob.tinkoff",
    "com.it.coffeelike",
    "com.kaspersky",
    "com.kazanexpress",
    "com.kontur",
    "com.logistic.sdek",
    "com.ltech.rusap",
    "com.mtsbank",
    "com.nizhniy_mobile",
    "com.octopod.russianpost",
    "com.platfomni",
    "com.prorodinki",
    "com.punicapp.whoosh",
    "com.quantron.sushimarket",
    "com.raiffeisen",
    "com.rosbank",
    "com.rosdomofon",
    "com.rubeacon.tashirpizza",
    "com.rusdev",
    "com.sberbank",
    "com.setka",
    "com.swiftsoft",
    "com.taxsee",
    "com.tcsbank",
    "com.tinkoff",
    "com.twinby",
    "com.vk.",
    "com.vkontakte",
    "com.warefly",
    "com.wildberries",
    "com.yandex",
    "com.zolla",
    "gb.sweetlifecl",
    "gpm.tnt_premier",
    "info.goodline",
    "io.ozon",
    "me.sovcombank",
    "one.belousov.wordgame",
    "starter.pokemoon.client",
    "today.maxi",
    "vesnasoft.teleform",
    "www.metro.com",
];

pub fn is_russian_app(package: &str) -> bool {
    PREFIXES.iter().any(|prefix| package.starts_with(prefix))
}

/// Only observer roles. Hidden VPN packages have their own, independent rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomaticRole {
    Java,
    Native,
    AppHiding,
    Ports,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExistingApps {
    Keep,
    Include,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RussianAppRule {
    pub roles: BTreeSet<AutomaticRole>,
    /// An unchecked role is an exception for the package, not its temporary UID.
    pub excluded: BTreeMap<String, BTreeSet<AutomaticRole>>,
}

impl AutomaticRole {
    fn enabled(self, app: &AppConfig) -> bool {
        match self {
            Self::Java => app.java,
            Self::Native => app.native.enabled,
            Self::AppHiding => app.app_hiding,
            Self::Ports => app.ports,
        }
    }

    fn enable(self, app: &mut AppConfig) {
        match self {
            Self::Java => app.java = true,
            Self::Native => app.native.enabled = true,
            Self::AppHiding => app.app_hiding = true,
            Self::Ports => app.ports = true,
        }
    }
}

impl RussianAppRule {
    pub fn is_empty(&self) -> bool {
        self.roles.is_empty() && self.excluded.is_empty()
    }

    pub(crate) fn manual_edit(
        &mut self,
        package: &str,
        field: ConfigAppField,
        updated: &AppConfig,
    ) {
        let role = match field {
            ConfigAppField::Java => AutomaticRole::Java,
            ConfigAppField::Native => AutomaticRole::Native,
            ConfigAppField::AppHiding => AutomaticRole::AppHiding,
            ConfigAppField::Ports => AutomaticRole::Ports,
            ConfigAppField::Hidden => return,
        };
        if role.enabled(updated) {
            if let Some(excluded) = self.excluded.get_mut(package) {
                excluded.remove(&role);
                if excluded.is_empty() {
                    self.excluded.remove(package);
                }
            }
        } else if self.roles.contains(&role) && is_russian_app(package) {
            self.excluded
                .entry(package.to_owned())
                .or_default()
                .insert(role);
        }
    }
}

/// Apply only to a complete inventory. At opt-in, "only new" keeps current
/// matches unchanged for newly enabled roles. A later profile or reinstall of
/// the same package inherits the same choices. Nothing here removes a role.
pub fn apply_matches(
    config: &mut CanonicalConfig,
    packages: &BTreeMap<String, Vec<u32>>,
    keep_existing: &BTreeSet<AutomaticRole>,
) {
    let rule = &mut config.settings.russian_apps;
    if rule.roles.is_empty() {
        return;
    }
    for (pkg, uids) in packages {
        if !is_russian_app(pkg)
            || !crate::canonical::valid_package(pkg)
            || !uids.iter().copied().any(vpnhide_native_policy::is_app_uid)
        {
            continue;
        }
        for &role in &rule.roles {
            if config.apps.get(pkg).is_some_and(|app| role.enabled(app))
                || rule
                    .excluded
                    .get(pkg)
                    .is_some_and(|roles| roles.contains(&role))
            {
                continue;
            }
            if keep_existing.contains(&role) {
                rule.excluded.entry(pkg.clone()).or_default().insert(role);
            } else {
                role.enable(config.apps.entry(pkg.clone()).or_default());
            }
        }
    }
}
