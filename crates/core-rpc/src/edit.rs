//! Typed field intents — the edit vocabulary a client submits, mirroring the
//! app's `CanonicalEdit` (CanonicalEditData.kt). A client sends the change it wants, never
//! an authoritative replacement of a screen snapshot; the core prepares each against fresh
//! state and can reject a stale one as a conflict.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, CanonicalConfig};

/// One typed edit against the canonical config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigEdit {
    /// A flat set of field intents committed as one operation against one base.
    /// Nested batches, whole replacements and repair commands are rejected.
    Batch { edits: Vec<ConfigEdit> },
    /// Flip a single boolean setting.
    Toggle { field: ConfigToggle, enabled: bool },
    /// Intent for newly enabled roles. Core resolves installed matches
    /// itself. A caller never replaces the package exceptions from a draft.
    RussianApps {
        roles: BTreeSet<crate::AutomaticRole>,
        existing: crate::ExistingApps,
    },
    /// Replace a whole string-set setting (e.g. the auto-hide exclusions).
    SettingSet {
        field: ConfigSetField,
        values: BTreeSet<String>,
    },
    /// Set one field of one app's config; an app left with no role is dropped.
    App {
        pkg: String,
        field: ConfigAppField,
        value: AppConfig,
    },
    /// Explicitly forget the package's roles, auto-hide membership and exclusion.
    /// Uninstallation and an ordinary role toggle never imply this edit.
    RemoveApp { pkg: String },
    /// Replace the whole config — a broad write set (import / reset).
    Replace { config: CanonicalConfig },
    /// Re-apply native activation without changing the durable config.
    /// Persisted intent and runtime application stay separate facts.
    RepairActivation,
}

/// Enough for every field of a broad app-role editor while keeping admission work bounded.
pub const MAX_BATCH_EDITS: usize = 4096;

/// A single boolean setting addressable by [`ConfigEdit::Toggle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigToggle {
    Filesystem,
    Debug,
    DebugSwitch,
    RememberSuperkey,
    AutoHideServices,
    AutoHideName,
}

/// A string-set setting addressable by [`ConfigEdit::SettingSet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigSetField {
    OptionalFeatures,
    AutoHideExcludedPackages,
    AutoHiddenPackages,
}

/// A per-app field addressable by [`ConfigEdit::App`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfigAppField {
    Java,
    Native,
    AppHiding,
    Ports,
    Hidden,
}
