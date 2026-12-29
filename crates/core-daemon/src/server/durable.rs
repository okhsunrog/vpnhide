//! Specialized worker actions. No caller supplies a phase list or combines
//! a reset, a credential change and a capture. Only the receipt crosses the storage boundary.
use super::*;
pub(super) use journal::CaptureChange;
use journal::CommandIntent;
use vpnhide_core_rpc::{ConfigToggle, LegacyImportMode};

pub(super) enum DurableAction {
    RecoverActivation,
    AuthorizeNative {
        /// Reconciliation has already resolved the UIDs. Boot projects its own policy.
        zygisk_wire: Option<String>,
    },
    ImportLegacyTargets {
        config: CanonicalConfig,
        persist_only: bool,
    },
    Capture {
        enabled: bool,
        change: CaptureChange,
    },
    SetSuperkey {
        remember: bool,
        superkey: String,
    },
    ClearSuperkey,
    Import {
        config: CanonicalConfig,
        cleanup_legacy: bool,
    },
    MigrateLegacy {
        config: CanonicalConfig,
        mode: LegacyImportMode,
    },
    CleanupLegacy,
    FullReset,
}

impl DurableAction {
    /// The non-secret request identity is independent of the effective
    /// settings, which may have a logging override.
    pub(super) fn intent(&self) -> CommandIntent {
        match self {
            Self::RecoverActivation => CommandIntent::RecoverActivation,
            Self::AuthorizeNative { .. } => CommandIntent::AuthorizeNative,
            Self::Capture { enabled, change } => CommandIntent::Capture {
                enabled: *enabled,
                change: *change,
            },
            Self::ImportLegacyTargets { .. } => CommandIntent::PrepareSelfTargets,
            Self::SetSuperkey { remember, .. } => CommandIntent::SetSuperkey {
                remember: *remember,
            },
            Self::ClearSuperkey => CommandIntent::ClearSuperkey,
            Self::Import {
                cleanup_legacy,
                config,
            } => CommandIntent::ImportSettings {
                request_sha256: journal::ReceiptValue::fingerprint(config),
                cleanup_legacy: *cleanup_legacy,
            },
            Self::MigrateLegacy { mode, .. } => CommandIntent::MigrateLegacy { mode: *mode },
            Self::CleanupLegacy => CommandIntent::CleanupLegacy,
            Self::FullReset => CommandIntent::FullReset,
        }
    }

    pub(super) fn import_config(&self) -> Option<&CanonicalConfig> {
        match self {
            Self::Import { config, .. } => Some(config),
            _ => None,
        }
    }

    pub(super) fn keeps_settings(&self) -> bool {
        matches!(
            self,
            Self::RecoverActivation | Self::AuthorizeNative { .. } | Self::CleanupLegacy
        )
    }

    pub(super) fn can_initialize(&self) -> bool {
        matches!(
            self,
            Self::ImportLegacyTargets { .. }
                | Self::Import { .. }
                | Self::MigrateLegacy { .. }
                | Self::FullReset
        )
    }

    pub(super) fn candidate(
        &mut self,
        current: Option<&CanonicalConfig>,
    ) -> Result<(CanonicalConfig, Vec<config_edit::FieldPath>), SubmitError> {
        use config_edit::{replacement_paths, toggle_path};
        let existing = || current.cloned().ok_or(SubmitError::Unavailable);
        Ok(match self {
            Self::RecoverActivation | Self::AuthorizeNative { .. } => (existing()?, vec![]),
            Self::CleanupLegacy => (current.cloned().unwrap_or_default(), vec![]),
            Self::Capture { enabled, .. } => {
                let mut next = existing()?;
                next.debug = *enabled;
                (next, vec![toggle_path(ConfigToggle::Debug)])
            }
            Self::SetSuperkey { .. } | Self::ClearSuperkey => {
                let mut next = existing()?;
                next.settings.remember_superkey =
                    matches!(self, Self::SetSuperkey { remember: true, .. });
                (next, vec![toggle_path(ConfigToggle::RememberSuperkey)])
            }
            Self::ImportLegacyTargets { config, .. } => {
                let paths = if let Some(base) = current {
                    let paths = config_edit::changed_app_paths(base, config);
                    if paths.len() > vpnhide_core_rpc::MAX_BATCH_EDITS {
                        return Err(SubmitError::Rejected {
                            reason: "too many config edits".into(),
                        });
                    }
                    paths
                } else {
                    replacement_paths()
                };
                (std::mem::take(config), paths)
            }
            Self::Import { config, .. } | Self::MigrateLegacy { config, .. } => {
                (std::mem::take(config), replacement_paths())
            }
            Self::FullReset => (CanonicalConfig::default(), replacement_paths()),
        })
    }

    pub(super) fn take_effect(&mut self) -> Option<(ConfigPhase, RootEffect)> {
        match self {
            Self::SetSuperkey { superkey, .. } => Some((
                ConfigPhase::Secret,
                RootEffect::SetSuperkey {
                    superkey: std::mem::take(superkey),
                },
            )),
            Self::ClearSuperkey => Some((ConfigPhase::Secret, RootEffect::ClearSuperkey)),
            Self::Import {
                cleanup_legacy: true,
                ..
            }
            | Self::MigrateLegacy { .. }
            | Self::CleanupLegacy => Some((ConfigPhase::Cleanup, RootEffect::DeleteLegacyConfig)),
            Self::FullReset => Some((ConfigPhase::Cleanup, RootEffect::FullReset)),
            Self::RecoverActivation
            | Self::AuthorizeNative { .. }
            | Self::ImportLegacyTargets { .. }
            | Self::Capture { .. }
            | Self::Import {
                cleanup_legacy: false,
                ..
            } => None,
        }
    }

    pub(super) fn phases(
        &self,
        native: bool,
        ports: bool,
        changed: bool,
        readback: bool,
    ) -> Vec<ConfigPhase> {
        use ConfigPhase::{Cleanup, Native, Persist, Ports, Secret};
        let targets = || {
            native
                .then_some(Native)
                .into_iter()
                .chain(ports.then_some(Ports))
        };
        match self {
            Self::CleanupLegacy => vec![Cleanup],
            Self::AuthorizeNative { .. } => vec![Native],
            Self::RecoverActivation => (readback || (!native && !ports))
                .then_some(Persist)
                .into_iter()
                .chain(targets())
                .collect(),
            Self::ImportLegacyTargets {
                persist_only: true, ..
            } => vec![Persist],
            Self::Capture { change, .. } => std::iter::once(Persist)
                .chain((native && (changed || *change != CaptureChange::Restore)).then_some(Native))
                .collect(),
            Self::SetSuperkey { .. } | Self::ClearSuperkey => {
                [Persist, Secret].into_iter().chain(targets()).collect()
            }
            Self::FullReset => std::iter::once(Persist)
                .chain(targets())
                .chain([Cleanup])
                .collect(),
            Self::ImportLegacyTargets {
                persist_only: false,
                ..
            }
            | Self::Import { .. }
            | Self::MigrateLegacy { .. } => {
                let cleanup = matches!(
                    self,
                    Self::Import {
                        cleanup_legacy: true,
                        ..
                    } | Self::MigrateLegacy { .. }
                );
                let mut plan = vec![Persist];
                if changed {
                    plan.extend(targets());
                }
                if cleanup {
                    plan.push(Cleanup);
                }
                plan
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConfigPhase::{Cleanup, Native, Persist, Ports, Secret};

    #[test]
    fn legacy_import_preserves_field_conflicts_and_never_uses_a_broad_write_on_merge() {
        let mut current = CanonicalConfig::default();
        current.apps.insert(
            "org.example.one".into(),
            vpnhide_core_rpc::AppConfig {
                java: true,
                ..Default::default()
            },
        );
        let mut config = current.clone();
        config.apps.get_mut("org.example.one").unwrap().ports = true;
        let mut action = DurableAction::ImportLegacyTargets {
            config: config.clone(),
            persist_only: true,
        };
        let (candidate, paths) = action.candidate(Some(&current)).unwrap();
        assert_eq!(candidate, config);
        assert_eq!(paths, ["apps/org.example.one/ports"]);
        let mut guard = config_edit::EditGuard::new(0);
        let base = BaseRef { revision: 0 };
        guard.record(&["apps/org.example.one/java".into()], 1);
        assert!(guard.check_paths(base, 1, Some(&paths)).is_ok());
        guard.record(&["apps/org.example.one".into()], 2);
        assert!(guard.check_paths(base, 2, Some(&paths)).is_err());
        let mut fresh = DurableAction::ImportLegacyTargets {
            config,
            persist_only: true,
        };
        assert_eq!(
            fresh.candidate(None).unwrap().1,
            config_edit::replacement_paths()
        );
    }

    #[test]
    fn explicit_repair_and_automatic_delivery_have_different_reach() {
        let repair = DurableAction::RecoverActivation;
        assert_eq!(repair.phases(false, true, false, false), [Ports]);
        assert_eq!(repair.phases(true, true, false, false), [Native, Ports]);
        assert_eq!(
            repair.phases(true, true, false, true),
            [Persist, Native, Ports]
        );
        assert_eq!(
            DurableAction::AuthorizeNative { zygisk_wire: None }.phases(true, true, false, false),
            [Native]
        );
    }

    #[test]
    fn cleanup_and_credentials_cannot_move_ahead_of_their_dependencies() {
        let import = DurableAction::Import {
            config: Default::default(),
            cleanup_legacy: true,
        };
        assert_eq!(
            import.phases(false, true, true, false),
            [Persist, Ports, Cleanup]
        );
        assert_eq!(import.phases(true, true, false, false), [Persist, Cleanup]);
        assert_eq!(
            DurableAction::CleanupLegacy.phases(true, true, false, false),
            [Cleanup]
        );
        assert_eq!(
            DurableAction::FullReset.phases(true, true, true, false),
            [Persist, Native, Ports, Cleanup]
        );
        assert_eq!(
            DurableAction::ClearSuperkey.phases(true, true, false, false),
            [Persist, Secret, Native, Ports]
        );
    }

    #[test]
    fn preparation_and_capture_do_not_gain_unrequested_effects() {
        let prepare = DurableAction::ImportLegacyTargets {
            config: CanonicalConfig::default(),
            persist_only: true,
        };
        assert_eq!(prepare.phases(true, true, true, false), [Persist]);
        let capture = |change| DurableAction::Capture {
            enabled: true,
            change,
        };
        assert_eq!(
            capture(CaptureChange::Acquire).phases(true, true, false, false),
            [Persist, Native]
        );
        assert_eq!(
            capture(CaptureChange::Restore).phases(true, true, false, false),
            [Persist]
        );
        assert_eq!(
            capture(CaptureChange::RetryRestore).phases(true, true, false, false),
            [Persist, Native]
        );
        assert_eq!(
            capture(CaptureChange::Restore).phases(true, true, true, false),
            [Persist, Native]
        );
    }
}
