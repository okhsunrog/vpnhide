//! Specialized worker actions. No caller supplies a phase list or combines
//! a reset, a credential change and a capture. Keep the existing journal codec.
use super::*;
use journal::CommandIntent;
use vpnhide_core_rpc::{ConfigToggle, LegacyImportMode};

pub(super) enum DurableAction {
    RecoverActivation,
    AuthorizeNative,
    ImportLegacyTargets {
        edit: ConfigEdit,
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

pub(super) enum CaptureChange {
    Acquire,
    Restore,
    RetryRestore,
}

impl DurableAction {
    /// Public request identity on disk. Never serialize the secret or change
    /// how pre-cutover Repair and capture records are recognized.
    pub(super) fn intent(&self) -> CommandIntent {
        match self {
            Self::RecoverActivation | Self::AuthorizeNative | Self::Capture { .. } => {
                CommandIntent::Edit
            }
            Self::ImportLegacyTargets { .. } => CommandIntent::PrepareSelfTargets,
            Self::SetSuperkey { remember, .. } => CommandIntent::SetSuperkey {
                remember: *remember,
            },
            Self::ClearSuperkey => CommandIntent::ClearSuperkey,
            Self::Import { cleanup_legacy, .. } => CommandIntent::Import {
                cleanup_legacy: *cleanup_legacy,
            },
            Self::MigrateLegacy { mode, .. } => CommandIntent::MigrateLegacy { mode: *mode },
            Self::CleanupLegacy => CommandIntent::CleanupLegacy,
            Self::FullReset => CommandIntent::FullReset,
        }
    }

    pub(super) fn take_edit(&mut self) -> ConfigEdit {
        match self {
            Self::RecoverActivation | Self::AuthorizeNative | Self::CleanupLegacy => {
                ConfigEdit::RepairActivation
            }
            Self::Capture { enabled, .. } => ConfigEdit::Toggle {
                field: ConfigToggle::Debug,
                enabled: *enabled,
            },
            Self::SetSuperkey { .. } | Self::ClearSuperkey => ConfigEdit::Toggle {
                field: ConfigToggle::RememberSuperkey,
                enabled: matches!(self, Self::SetSuperkey { remember: true, .. }),
            },
            Self::ImportLegacyTargets { edit, .. } => {
                std::mem::replace(edit, ConfigEdit::RepairActivation)
            }
            Self::Import { config, .. } | Self::MigrateLegacy { config, .. } => {
                ConfigEdit::Replace {
                    config: std::mem::take(config),
                }
            }
            Self::FullReset => ConfigEdit::Replace {
                config: CanonicalConfig::default(),
            },
        }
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
            | Self::AuthorizeNative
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
            Self::AuthorizeNative => vec![Native],
            Self::RecoverActivation => (readback || (!native && !ports))
                .then_some(Persist)
                .into_iter()
                .chain(targets())
                .collect(),
            Self::ImportLegacyTargets {
                persist_only: true, ..
            } => vec![Persist],
            Self::Capture {
                change: CaptureChange::Acquire,
                ..
            } => std::iter::once(Persist)
                .chain(native.then_some(Native))
                .collect(),
            Self::SetSuperkey { .. } | Self::ClearSuperkey => {
                [Persist, Secret].into_iter().chain(targets()).collect()
            }
            Self::FullReset => std::iter::once(Persist)
                .chain(targets())
                .chain([Cleanup])
                .collect(),
            Self::Capture {
                change: CaptureChange::RetryRestore,
                ..
            } => std::iter::once(Persist).chain(targets()).collect(),
            Self::Capture {
                change: CaptureChange::Restore,
                ..
            }
            | Self::ImportLegacyTargets {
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
    fn explicit_repair_and_automatic_delivery_have_different_reach() {
        let repair = DurableAction::RecoverActivation;
        assert_eq!(repair.phases(false, true, false, false), [Ports]);
        assert_eq!(repair.phases(true, true, false, false), [Native, Ports]);
        assert_eq!(
            repair.phases(true, true, false, true),
            [Persist, Native, Ports]
        );
        assert_eq!(
            DurableAction::AuthorizeNative.phases(true, true, false, false),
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
            edit: ConfigEdit::Batch { edits: vec![] },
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
            [Persist, Native, Ports]
        );
    }
}
