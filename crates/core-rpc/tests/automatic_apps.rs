use std::collections::{BTreeMap, BTreeSet};

use vpnhide_core_rpc::{
    AppConfig,
    AutomaticRole::{self, *},
    CanonicalConfig, ConfigAppField, ConfigEdit, ExistingApps, NativeRole, PortPolicy,
    automatic_apps::{apply_matches, is_russian_app},
    canonical::{parse_import, to_json_string},
    config_edit::apply_canonical_edit,
};

fn rule(base: &CanonicalConfig, roles: &[AutomaticRole]) -> CanonicalConfig {
    apply_canonical_edit(
        base,
        &ConfigEdit::RussianApps {
            roles: roles.iter().copied().collect(),
            existing: ExistingApps::Include,
        },
    )
}

fn installed() -> BTreeMap<String, Vec<u32>> {
    BTreeMap::from([
        ("ru.example".into(), vec![10_015, 1_010_015]),
        ("com.yandex.app".into(), vec![1_010_050]),
        ("ru.system".into(), vec![1_001_000]),
        ("ru.missing".into(), vec![]),
        ("com.global".into(), vec![10_017]),
        ("dev.okhsunrog.vpnhide".into(), vec![10_109]),
    ])
}

#[test]
fn old_settings_are_inert_and_rule_data_cannot_silently_disappear() {
    let mut config = parse_import(r#"{"version":1,"apps":{},"settings":{}}"#).unwrap();
    apply_matches(&mut config, &installed(), &BTreeSet::new());
    assert_eq!(config, CanonicalConfig::default());
    assert!(!to_json_string(&config).contains("russianApps"));
    for malformed in [
        "null",
        "true",
        r#"{"roles":["hidden"],"excluded":{}}"#,
        r#"{"roles":["ports"],"except":{}}"#,
        r#"{"roles":["native"],"excluded":{"bad/pkg":["native"]}}"#,
        r#"{"roles":[],"excluded":{"ru.app":[]}}"#,
    ] {
        let input = format!(r#"{{"settings":{{"russianApps":{malformed}}}}}"#);
        assert!(parse_import(&input).is_err(), "{input}");
    }
}

#[test]
fn released_case_sensitive_filter_and_complete_uid_lists() {
    for name in [
        "ru.example",
        "com.FoodSoul",
        "com.yandex.app",
        "com.vk.client",
    ] {
        assert!(is_russian_app(name), "{name}");
    }
    for name in [
        "org.example.ru",
        "RU.example",
        "com.foodsoul",
        "com.vk",
        "com.android.settings",
    ] {
        assert!(!is_russian_app(name), "{name}");
    }
    let mut config = rule(
        &CanonicalConfig::default(),
        &[Java, Native, Ports, AppHiding],
    );
    apply_matches(&mut config, &installed(), &BTreeSet::new());
    assert_eq!(
        config.apps.keys().cloned().collect::<Vec<_>>(),
        ["com.yandex.app", "ru.example"]
    );
    for app in config.apps.values() {
        assert!(app.java && app.native.enabled && app.ports && app.app_hiding);
        assert!(!app.hidden);
    }
    assert!(config.settings.auto_hidden_packages.is_empty());
    let saved = config.clone();
    apply_matches(&mut config, &installed(), &BTreeSet::new());
    assert_eq!(saved, config);
    assert_eq!(saved, parse_import(&to_json_string(&config)).unwrap());
}

#[test]
fn only_new_preserves_current_matches_and_only_applies_to_added_roles() {
    let mut config = rule(&CanonicalConfig::default(), &[Java, Native]);
    config.apps.insert(
        "ru.example".into(),
        AppConfig {
            java: true,
            java_hooks: Some(vec!["custom".into()]),
            ..Default::default()
        },
    );
    let keep = config.settings.russian_apps.roles.clone();
    apply_matches(&mut config, &installed(), &keep);
    assert_eq!(config.apps.len(), 1);
    assert_eq!(
        config.settings.russian_apps.excluded["ru.example"],
        BTreeSet::from([Native])
    );
    assert_eq!(
        config.settings.russian_apps.excluded["com.yandex.app"],
        keep
    );
    let mut later = installed();
    later.insert("ru.later".into(), vec![10_201]);
    config = rule(&config, &[Java, Native, Ports]);
    apply_matches(&mut config, &later, &BTreeSet::from([Ports]));
    assert!(config.apps["ru.later"].java && config.apps["ru.later"].native.enabled);
    assert!(!config.apps["ru.later"].ports);
    assert_eq!(
        config.apps["ru.example"].java_hooks.as_ref().unwrap(),
        &["custom"]
    );
    assert!(!config.apps["ru.example"].native.enabled);
    assert!(!config.apps.contains_key("com.yandex.app"));
    later.insert("ru.brandnew".into(), vec![1_013_334]);
    apply_matches(&mut config, &later, &BTreeSet::new());
    assert!(config.apps["ru.brandnew"].ports);
}

#[test]
fn exceptions_are_per_role_and_survive_removal_uid_change_restart_and_toggling() {
    let mut config = rule(
        &CanonicalConfig::default(),
        &[Java, Native, AppHiding, Ports],
    );
    let pkg = "ru.example";
    let overrides = NativeRole {
        enabled: true,
        kernel: Some(vec!["custom".into()]),
        ..Default::default()
    };
    let policy = PortPolicy {
        mode: "block".into(),
        preset: None,
        rules: vec![],
    };
    config.apps.insert(
        pkg.into(),
        AppConfig {
            native: overrides.clone(),
            ports: true,
            port_policy: Some(policy.clone()),
            hidden: true,
            ..Default::default()
        },
    );
    let mut packages = installed();
    apply_matches(&mut config, &packages, &BTreeSet::new());
    assert_eq!(config.apps[pkg].native, overrides);
    assert_eq!(config.apps[pkg].port_policy, Some(policy));
    assert!(config.apps[pkg].hidden);
    let edit = |enabled| ConfigEdit::App {
        pkg: pkg.into(),
        field: ConfigAppField::Java,
        value: AppConfig {
            java: enabled,
            ..Default::default()
        },
    };
    config = apply_canonical_edit(&config, &edit(false));
    assert_eq!(
        config.settings.russian_apps.excluded[pkg],
        BTreeSet::from([Java])
    );
    packages.remove(pkg);
    apply_matches(&mut config, &packages, &BTreeSet::new());
    assert!(config.apps[pkg].native.enabled);
    config = rule(&config, &[]);
    let unchanged = config.clone();
    packages.insert(pkg.into(), vec![12_345]);
    apply_matches(&mut config, &packages, &BTreeSet::new());
    assert_eq!(config, unchanged);
    config = rule(&config, &[Java, Native]);
    apply_matches(&mut config, &packages, &BTreeSet::new());
    assert!(!config.apps[pkg].java && config.apps[pkg].ports && config.apps[pkg].app_hiding);
    assert!(
        apply_canonical_edit(&config, &edit(true))
            .settings
            .russian_apps
            .excluded
            .is_empty()
    );
    config = apply_canonical_edit(&config, &ConfigEdit::RemoveApp { pkg: pkg.into() });
    assert!(!config.apps.contains_key(pkg) && config.settings.russian_apps.excluded.is_empty());
    apply_matches(&mut config, &packages, &BTreeSet::new());
    assert!(config.apps[pkg].java && config.apps[pkg].native.enabled && !config.apps[pkg].ports);
}
