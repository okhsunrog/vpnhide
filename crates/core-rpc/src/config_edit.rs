//! One pure config-edit reducer, field schema and validation contract for Core
//! and local APK draft previews. The app has no separate reducer implementation.
//!
//! `apply_canonical_edit(config, edit) -> config` is a pure function: no I/O, no clock, no
//! randomness. Core applies each accepted edit against its *fresh* config (§5), so unrelated
//! fields merge naturally — an edit only rewrites the field it names.

use crate::{AppConfig, CanonicalConfig, ConfigAppField, ConfigEdit, ConfigSetField, ConfigToggle};

/// The optional-feature key the filesystem-hiding toggle maps to (mirrors
/// `OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS`; the `filesystem_iface_paths` hook name).
pub const FILESYSTEM_FEATURE: &str = "filesystem_iface_paths";

/// An app with no role at all is dropped from `apps`.
pub fn has_any_role(app: &AppConfig) -> bool {
    app.java || app.native.enabled || app.app_hiding || app.ports || app.hidden
}

/// Apply one typed edit to a config, returning the new config. Pure.
pub fn apply_canonical_edit(config: &CanonicalConfig, edit: &ConfigEdit) -> CanonicalConfig {
    if let ConfigEdit::Replace { config } = edit {
        return config.clone();
    }
    let mut next = config.clone();
    apply_in_place(&mut next, edit);
    next
}

/// Mutate only this request's private candidate. A batch never clones the
/// whole configuration for each field or exposes a partial change.
fn apply_in_place(next: &mut CanonicalConfig, edit: &ConfigEdit) {
    match edit {
        ConfigEdit::Batch { edits } => {
            for edit in edits {
                apply_in_place(next, edit);
            }
        }
        ConfigEdit::Toggle { field, enabled } => apply_toggle(next, *field, *enabled),
        ConfigEdit::RussianApps { roles, .. } => next.settings.russian_apps.roles.clone_from(roles),
        ConfigEdit::SettingSet { field, values } => match field {
            ConfigSetField::OptionalFeatures => next.settings.optional_features = values.clone(),
            ConfigSetField::AutoHideExcludedPackages => {
                next.settings.auto_hide_excluded_packages = values.clone();
            }
            ConfigSetField::AutoHiddenPackages => {
                next.settings.auto_hidden_packages = values.clone();
            }
        },
        ConfigEdit::App { pkg, field, value } => {
            let merged = merge_app(
                next.apps.get(pkg).unwrap_or(&AppConfig::default()),
                value,
                *field,
            );
            next.settings.russian_apps.manual_edit(pkg, *field, &merged);
            if has_any_role(&merged) {
                next.apps.insert(pkg.clone(), merged);
            } else {
                next.apps.remove(pkg);
            }
        }
        ConfigEdit::RemoveApp { pkg } => {
            next.apps.remove(pkg);
            next.settings.auto_hidden_packages.remove(pkg);
            next.settings.auto_hide_excluded_packages.remove(pkg);
            next.settings.russian_apps.excluded.remove(pkg);
        }
        ConfigEdit::Replace { config } => next.clone_from(config),
        ConfigEdit::RepairActivation => {}
    }
}

fn apply_toggle(config: &mut CanonicalConfig, field: ConfigToggle, enabled: bool) {
    match field {
        ConfigToggle::Filesystem => {
            if enabled {
                config
                    .settings
                    .optional_features
                    .insert(FILESYSTEM_FEATURE.to_owned());
            } else {
                config.settings.optional_features.remove(FILESYSTEM_FEATURE);
            }
        }
        ConfigToggle::Debug => config.debug = enabled,
        ConfigToggle::DebugSwitch => config.debug_switch = enabled,
        ConfigToggle::RememberSuperkey => config.settings.remember_superkey = enabled,
        ConfigToggle::AutoHideServices => config.settings.auto_hide_vpn_services = enabled,
        ConfigToggle::AutoHideName => config.settings.auto_hide_vpn_name = enabled,
    }
}

/// Merge only the named role, preserving unrelated fresh fields.
fn merge_app(base: &AppConfig, next: &AppConfig, field: ConfigAppField) -> AppConfig {
    let mut app = base.clone();
    match field {
        ConfigAppField::Java => {
            app.java = next.java;
            app.java_hooks = next.java_hooks.clone();
        }
        ConfigAppField::Native => app.native = next.native.clone(),
        ConfigAppField::AppHiding => app.app_hiding = next.app_hiding,
        ConfigAppField::Ports => {
            app.ports = next.ports;
            app.port_policy = next.port_policy.clone();
        }
        ConfigAppField::Hidden => app.hidden = next.hidden,
    }
    app
}

/// Read a field for local draft rendering/diff; the writer uses the same schema.
pub fn toggle_value(config: &CanonicalConfig, field: ConfigToggle) -> bool {
    match field {
        ConfigToggle::Filesystem => config
            .settings
            .optional_features
            .contains(FILESYSTEM_FEATURE),
        ConfigToggle::Debug => config.debug,
        ConfigToggle::DebugSwitch => config.debug_switch,
        ConfigToggle::RememberSuperkey => config.settings.remember_superkey,
        ConfigToggle::AutoHideServices => config.settings.auto_hide_vpn_services,
        ConfigToggle::AutoHideName => config.settings.auto_hide_vpn_name,
    }
}

pub fn set_value(
    config: &CanonicalConfig,
    field: ConfigSetField,
) -> &std::collections::BTreeSet<String> {
    match field {
        ConfigSetField::OptionalFeatures => &config.settings.optional_features,
        ConfigSetField::AutoHideExcludedPackages => &config.settings.auto_hide_excluded_packages,
        ConfigSetField::AutoHiddenPackages => &config.settings.auto_hidden_packages,
    }
}

/// Field deltas preserve unrelated fresh-state changes. This is not a broad
/// snapshot replacement, nor does a delta erase explicit same-value intent.
pub fn diff_fields(base: &CanonicalConfig, desired: &CanonicalConfig) -> Vec<ConfigEdit> {
    let mut edits = Vec::new();
    if base.settings.russian_apps.roles != desired.settings.russian_apps.roles {
        edits.push(ConfigEdit::RussianApps {
            roles: desired.settings.russian_apps.roles.clone(),
            existing: crate::ExistingApps::Keep,
        });
    }
    // Filesystem is represented by the optional-feature set, not twice.
    for field in [
        ConfigToggle::Debug,
        ConfigToggle::DebugSwitch,
        ConfigToggle::RememberSuperkey,
        ConfigToggle::AutoHideServices,
        ConfigToggle::AutoHideName,
    ] {
        let enabled = toggle_value(desired, field);
        if toggle_value(base, field) != enabled {
            edits.push(ConfigEdit::Toggle { field, enabled });
        }
    }
    for field in [
        ConfigSetField::OptionalFeatures,
        ConfigSetField::AutoHideExcludedPackages,
        ConfigSetField::AutoHiddenPackages,
    ] {
        let values = set_value(desired, field);
        if set_value(base, field) != values {
            edits.push(ConfigEdit::SettingSet {
                field,
                values: values.clone(),
            });
        }
    }
    visit_app_changes(base, desired, |pkg, field, app| {
        edits.push(ConfigEdit::App {
            pkg: pkg.to_owned(),
            field,
            value: app.clone(),
        });
    });
    edits
}

/// Legacy package import only changes app roles. Compute its conflict paths
/// without copying an entire app for every changed role.
pub fn changed_app_paths(base: &CanonicalConfig, desired: &CanonicalConfig) -> Vec<FieldPath> {
    let mut paths = Vec::new();
    visit_app_changes(base, desired, |pkg, field, _| {
        paths.push(format!("apps/{pkg}/{}", app_field_segment(field)));
    });
    paths.sort_unstable();
    paths
}

fn visit_app_changes(
    base: &CanonicalConfig,
    desired: &CanonicalConfig,
    mut visit: impl FnMut(&str, ConfigAppField, &AppConfig),
) {
    let packages: std::collections::BTreeSet<_> =
        base.apps.keys().chain(desired.apps.keys()).collect();
    let empty = AppConfig::default();
    for pkg in packages {
        let previous = base.apps.get(pkg).unwrap_or(&empty);
        let app = desired.apps.get(pkg).unwrap_or(&empty);
        if previous == app {
            continue;
        }
        for field in [
            ConfigAppField::Java,
            ConfigAppField::Native,
            ConfigAppField::AppHiding,
            ConfigAppField::Ports,
            ConfigAppField::Hidden,
        ] {
            if merge_app(previous, app, field) != *previous {
                visit(pkg, field, app);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NativeRole, Settings};
    use std::collections::BTreeSet;

    fn empty() -> CanonicalConfig {
        CanonicalConfig::default()
    }

    fn app_with(native: bool) -> AppConfig {
        AppConfig {
            native: NativeRole {
                enabled: native,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn toggles_set_their_field() {
        let mut c = empty();
        c = apply_canonical_edit(
            &c,
            &ConfigEdit::Toggle {
                field: ConfigToggle::Debug,
                enabled: true,
            },
        );
        assert!(c.debug);
        c = apply_canonical_edit(
            &c,
            &ConfigEdit::Toggle {
                field: ConfigToggle::AutoHideName,
                enabled: true,
            },
        );
        assert!(c.settings.auto_hide_vpn_name);
    }

    #[test]
    fn filesystem_toggle_adds_and_removes_the_feature() {
        let on = apply_canonical_edit(
            &empty(),
            &ConfigEdit::Toggle {
                field: ConfigToggle::Filesystem,
                enabled: true,
            },
        );
        assert!(on.settings.optional_features.contains(FILESYSTEM_FEATURE));
        let off = apply_canonical_edit(
            &on,
            &ConfigEdit::Toggle {
                field: ConfigToggle::Filesystem,
                enabled: false,
            },
        );
        assert!(!off.settings.optional_features.contains(FILESYSTEM_FEATURE));
    }

    #[test]
    fn setting_set_replaces_the_whole_set() {
        let c = apply_canonical_edit(
            &empty(),
            &ConfigEdit::SettingSet {
                field: ConfigSetField::AutoHideExcludedPackages,
                values: BTreeSet::from(["com.bank".to_owned()]),
            },
        );
        assert_eq!(
            c.settings.auto_hide_excluded_packages,
            BTreeSet::from(["com.bank".to_owned()])
        );
    }

    #[test]
    fn app_edit_merges_only_the_named_field() {
        // Start with an app that hides; edit only its Native field.
        let mut c = empty();
        c.apps.insert(
            "com.x".into(),
            AppConfig {
                hidden: true,
                ..Default::default()
            },
        );
        let edited = apply_canonical_edit(
            &c,
            &ConfigEdit::App {
                pkg: "com.x".into(),
                field: ConfigAppField::Native,
                value: app_with(true),
            },
        );
        let app = &edited.apps["com.x"];
        assert!(app.native.enabled, "native field applied");
        assert!(app.hidden, "hidden preserved — only Native was merged");
    }

    #[test]
    fn an_app_left_with_no_role_is_dropped() {
        let mut c = empty();
        c.apps.insert("com.x".into(), app_with(true)); // only native
        // Turn native off via an App edit: the app now has no role -> removed.
        let edited = apply_canonical_edit(
            &c,
            &ConfigEdit::App {
                pkg: "com.x".into(),
                field: ConfigAppField::Native,
                value: app_with(false),
            },
        );
        assert!(!edited.apps.contains_key("com.x"));
    }

    #[test]
    fn remove_app_drops_it() {
        let mut c = empty();
        c.apps.insert("com.x".into(), app_with(true));
        let edited = apply_canonical_edit(
            &c,
            &ConfigEdit::RemoveApp {
                pkg: "com.x".into(),
            },
        );
        assert!(edited.apps.is_empty());
    }

    #[test]
    fn forget_packages_clears_their_rules_and_exceptions_but_an_ordinary_role_edit_does_not() {
        let mut config = empty();
        config.apps.insert("com.roles".into(), app_with(true));
        config.apps.insert("com.keep".into(), app_with(true));
        config.settings.auto_hidden_packages = ["com.auto".into(), "com.keep".into()].into();
        config.settings.auto_hide_excluded_packages = [
            "com.roles".into(),
            "com.exclusion".into(),
            "com.stays".into(),
        ]
        .into();
        let toggled = apply_canonical_edit(
            &config,
            &ConfigEdit::App {
                pkg: "com.roles".into(),
                field: ConfigAppField::Native,
                value: AppConfig::default(),
            },
        );
        assert!(
            toggled
                .settings
                .auto_hide_excluded_packages
                .contains("com.roles")
        );
        let edit = ConfigEdit::Batch {
            edits: ["com.roles", "com.exclusion", "com.auto"]
                .map(|pkg| ConfigEdit::RemoveApp { pkg: pkg.into() })
                .into(),
        };
        let next = apply_canonical_edit(&config, &edit);
        assert_eq!(next.apps, [("com.keep".into(), app_with(true))].into());
        assert_eq!(
            next.settings.auto_hidden_packages,
            ["com.keep".into()].into()
        );
        assert_eq!(
            next.settings.auto_hide_excluded_packages,
            ["com.stays".into()].into()
        );
        assert_eq!(apply_canonical_edit(&next, &edit), next);
        assert_eq!(
            apply_canonical_edit(
                &config,
                &ConfigEdit::Batch {
                    edits: diff_fields(&config, &next)
                }
            ),
            next
        );
    }

    #[test]
    fn replace_swaps_the_whole_config() {
        let replacement = CanonicalConfig {
            debug: true,
            settings: Settings {
                auto_hide_vpn_name: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let edited = apply_canonical_edit(
            &empty(),
            &ConfigEdit::Replace {
                config: replacement.clone(),
            },
        );
        assert_eq!(edited, replacement);
    }

    #[test]
    fn batch_merges_each_field_against_the_previous_one_and_leaves_the_input_untouched() {
        let mut current = empty();
        current.apps.insert("com.keep".into(), app_with(true));
        current.apps.insert("com.edit".into(), app_with(true));
        let original = current.clone();
        let edits = vec![
            ConfigEdit::RemoveApp {
                pkg: "com.edit".into(),
            },
            ConfigEdit::App {
                pkg: "com.edit".into(),
                field: ConfigAppField::Java,
                value: AppConfig {
                    java: true,
                    ..Default::default()
                },
            },
            ConfigEdit::App {
                pkg: "com.edit".into(),
                field: ConfigAppField::Ports,
                value: AppConfig {
                    ports: true,
                    ..Default::default()
                },
            },
            ConfigEdit::Toggle {
                field: ConfigToggle::DebugSwitch,
                enabled: true,
            },
        ];
        let next = apply_canonical_edit(&current, &ConfigEdit::Batch { edits });
        assert_eq!(current, original);
        assert!(next.debug_switch);
        assert_eq!(next.apps["com.keep"], original.apps["com.keep"]);
        let edited = &next.apps["com.edit"];
        assert!(edited.java && edited.ports && !edited.native.enabled);
    }

    #[test]
    fn applying_against_fresh_merges_unrelated_fields() {
        // Two edits to different fields compose without clobbering each other.
        let a = apply_canonical_edit(
            &empty(),
            &ConfigEdit::Toggle {
                field: ConfigToggle::Debug,
                enabled: true,
            },
        );
        let b = apply_canonical_edit(
            &a,
            &ConfigEdit::Toggle {
                field: ConfigToggle::RememberSuperkey,
                enabled: true,
            },
        );
        assert!(b.debug && b.settings.remember_superkey);
    }
}

/// A config field path for conflict detection (mirrors Kotlin `ConfigField` segments).
/// Examples: `debug`, `settings/autoHideVpnName`, `apps/com.x/native`, `apps/com.x`.
pub type FieldPath = String;

/// Whether two field paths overlap (prefix relationship), matching `configFieldsOverlap`.
pub fn fields_overlap(a: &str, b: &str) -> bool {
    let a: Vec<&str> = a.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<&str> = b.split('/').filter(|s| !s.is_empty()).collect();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    (a.len() >= b.len() && a[..b.len()] == b[..]) || (b.len() >= a.len() && b[..a.len()] == a[..])
}

pub fn replacement_paths() -> Vec<FieldPath> {
    vec![
        "apps".into(),
        "settings".into(),
        "debug".into(),
        "debugSwitch".into(),
    ]
}

/// The write set of an edit — the fields it intends to change (§5).
pub fn write_set(edit: &ConfigEdit) -> Vec<FieldPath> {
    match edit {
        ConfigEdit::Batch { edits } => edits
            .iter()
            .flat_map(write_set)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
        ConfigEdit::Toggle { field, .. } => vec![toggle_path(*field)],
        ConfigEdit::RussianApps { .. } => vec!["settings/russianApps/roles".into()],
        ConfigEdit::SettingSet { field, .. } => vec![set_field_path(*field)],
        ConfigEdit::App { pkg, field, .. } => {
            vec![format!("apps/{pkg}/{}", app_field_segment(*field))]
        }
        ConfigEdit::RemoveApp { pkg } => vec![
            format!("apps/{pkg}"),
            format!("settings/russianApps/excluded/{pkg}"),
            format!(
                "{}/{pkg}",
                set_field_path(ConfigSetField::AutoHiddenPackages)
            ),
            format!(
                "{}/{pkg}",
                set_field_path(ConfigSetField::AutoHideExcludedPackages)
            ),
        ],
        // Import / reset: broad domains — any change under these since base conflicts.
        ConfigEdit::Replace { .. } => replacement_paths(),
        // Activation repair does not rewrite canonical fields.
        ConfigEdit::RepairActivation => Vec::new(),
    }
}

/// A batch is one bounded, atomic field-intent operation. Imports and activation repair
/// are separate commands; nesting cannot hide a broad replacement or unbounded work.
pub fn validate_edit(edit: &ConfigEdit) -> Result<(), String> {
    let ConfigEdit::Batch { edits } = edit else {
        return Ok(());
    };
    if edits.len() > crate::MAX_BATCH_EDITS {
        return Err("too many config edits".into());
    }
    if edits.len() > 1
        && edits
            .iter()
            .any(|e| matches!(e, ConfigEdit::RussianApps { .. }))
    {
        return Err("set automatic roles separately from individual edits".into());
    }
    if edits.iter().any(|edit| {
        matches!(
            edit,
            ConfigEdit::Batch { .. } | ConfigEdit::Replace { .. } | ConfigEdit::RepairActivation
        )
    }) {
        return Err("config batch accepts field edits only".into());
    }
    Ok(())
}

/// The daemon validates the resulting canonical value, including clients that talk
/// directly to RPC. A typed FFI request must not bypass the shared disk-codec contract.
pub fn validate_candidate(candidate: &CanonicalConfig) -> Result<(), String> {
    if candidate.version != 1 {
        return Err("unsupported canonical config version".into());
    }
    let json = crate::canonical::to_json_string(candidate);
    if json.len() > crate::canonical::MAX_CONFIG_BYTES {
        return Err("canonical config exceeds 512 KiB".into());
    }
    // The normalized RPC shape is larger than the compact legacy disk codec.
    // Reserve half the frame for observations, receipts and the tarpc envelope.
    if serde_json::to_vec(candidate)
        .map_err(|e| e.to_string())?
        .len()
        > crate::canonical::MAX_CONFIG_BYTES
    {
        return Err("canonical RPC config exceeds 512 KiB".into());
    }
    match crate::canonical::parse_status(&json) {
        Ok(crate::canonical::ConfigLoad::Present(parsed)) if parsed == *candidate => Ok(()),
        _ => Err("config does not round-trip through the canonical codec".into()),
    }
}

pub fn toggle_path(field: ConfigToggle) -> FieldPath {
    match field {
        ConfigToggle::Filesystem => "settings/optionalFeatures".into(),
        ConfigToggle::Debug => "debug".into(),
        ConfigToggle::DebugSwitch => "debugSwitch".into(),
        ConfigToggle::RememberSuperkey => "settings/rememberSuperkey".into(),
        ConfigToggle::AutoHideServices => "settings/autoHideVpnServices".into(),
        ConfigToggle::AutoHideName => "settings/autoHideVpnName".into(),
    }
}

fn set_field_path(field: ConfigSetField) -> FieldPath {
    match field {
        ConfigSetField::OptionalFeatures => "settings/optionalFeatures".into(),
        ConfigSetField::AutoHideExcludedPackages => "settings/autoHideExcludedPackages".into(),
        ConfigSetField::AutoHiddenPackages => "settings/autoHiddenPackages".into(),
    }
}

fn app_field_segment(field: ConfigAppField) -> &'static str {
    match field {
        ConfigAppField::Java => "java",
        ConfigAppField::Native => "native",
        ConfigAppField::AppHiding => "appHiding",
        ConfigAppField::Ports => "ports",
        ConfigAppField::Hidden => "hidden",
    }
}

/// Field-level optimistic concurrency against a map of last-writer revisions.
///
/// Unrelated fields written after `base.revision` do not conflict; a write to the
/// same field (or an overlapping path) after `base` is `Conflict`. Import/reset
/// (`Replace`) uses broad domains so any overlapping change since base conflicts.
///
/// `base.revision == current_revision` always succeeds (fresh). `base.revision` greater
/// than current is rejected as unavailable/skew.
pub fn conflict_field(
    base_revision: u64,
    current_revision: u64,
    edit: &ConfigEdit,
    field_revisions: &std::collections::BTreeMap<FieldPath, u64>,
) -> Option<FieldPath> {
    conflict_path(
        base_revision,
        current_revision,
        &write_set(edit),
        field_revisions,
    )
}

pub fn conflict_path(
    base_revision: u64,
    current_revision: u64,
    writes: &[FieldPath],
    field_revisions: &std::collections::BTreeMap<FieldPath, u64>,
) -> Option<FieldPath> {
    if base_revision > current_revision {
        return Some("config".into());
    }
    if base_revision == current_revision {
        return None;
    }
    for write in writes {
        for (written, &rev) in field_revisions {
            if rev > base_revision && fields_overlap(write, written) {
                return Some(write.clone());
            }
        }
    }
    None
}

/// Record that `writes` were committed at `revision`.
pub fn note_writes(
    field_revisions: &mut std::collections::BTreeMap<FieldPath, u64>,
    writes: &[FieldPath],
    revision: u64,
) {
    for w in writes {
        field_revisions
            .entry(w.clone())
            .and_modify(|last| *last = (*last).max(revision))
            .or_insert(revision);
    }
}

#[cfg(test)]
mod conflict_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn unrelated_fields_do_not_conflict() {
        let mut revs = BTreeMap::new();
        revs.insert("debug".into(), 2);
        let edit = ConfigEdit::Toggle {
            field: ConfigToggle::AutoHideName,
            enabled: true,
        };
        assert_eq!(conflict_field(1, 2, &edit, &revs), None);
    }

    #[test]
    fn same_field_conflicts() {
        let mut revs = BTreeMap::new();
        revs.insert("debug".into(), 2);
        let edit = ConfigEdit::Toggle {
            field: ConfigToggle::Debug,
            enabled: false,
        };
        assert_eq!(conflict_field(1, 2, &edit, &revs).as_deref(), Some("debug"));
    }

    #[test]
    fn replace_conflicts_with_any_domain_change() {
        let mut revs = BTreeMap::new();
        revs.insert("debug".into(), 2);
        let edit = ConfigEdit::Replace {
            config: CanonicalConfig::default(),
        };
        assert!(conflict_field(1, 2, &edit, &revs).is_some());
    }

    #[test]
    fn remove_app_overlaps_app_field() {
        assert!(fields_overlap("apps/com.x", "apps/com.x/native"));
        let mut revs = BTreeMap::new();
        revs.insert("apps/com.x/native".into(), 3);
        let edit = ConfigEdit::RemoveApp {
            pkg: "com.x".into(),
        };
        assert_eq!(
            conflict_field(1, 3, &edit, &revs).as_deref(),
            Some("apps/com.x")
        );
        for field in [
            ConfigSetField::AutoHiddenPackages,
            ConfigSetField::AutoHideExcludedPackages,
        ] {
            let revs = BTreeMap::from([(set_field_path(field), 3)]);
            assert!(conflict_field(1, 3, &edit, &revs).is_some());
        }
        let revs = BTreeMap::from([("settings/autoHideExcludedPackages/com.other".into(), 3)]);
        assert_eq!(conflict_field(1, 3, &edit, &revs), None);
    }

    #[test]
    fn repair_activation_never_field_conflicts() {
        let mut revs = BTreeMap::new();
        revs.insert("debug".into(), 9);
        assert_eq!(
            conflict_field(1, 9, &ConfigEdit::RepairActivation, &revs),
            None
        );
    }
}
