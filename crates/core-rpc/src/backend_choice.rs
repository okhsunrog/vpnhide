//! Device-local backend intent is separate from portable canonical settings.
use crate::{NativeBackend, OperationId};
use serde::{Deserialize, Serialize};

/// Operator intent. Builtin belongs to the kernel and is never selectable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendPreference {
    #[default]
    Auto,
    Kmod,
    Kpm,
    Zygisk,
}

impl BackendPreference {
    pub const OPTIONS: [Self; 4] = [Self::Auto, Self::Kmod, Self::Kpm, Self::Zygisk];

    pub fn backend(self) -> Option<NativeBackend> {
        match self {
            Self::Auto => None,
            Self::Kmod => Some(NativeBackend::Kmod),
            Self::Kpm => Some(NativeBackend::Kpm),
            Self::Zygisk => Some(NativeBackend::Zygisk),
        }
    }
}

/// Internal selection constraint and existing disk encoding. A same-boot
/// restore can pin any previously verified recipient including Builtin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendChoice {
    #[default]
    Auto,
    Fixed {
        backend: NativeBackend,
    },
}

impl From<BackendPreference> for BackendChoice {
    fn from(preference: BackendPreference) -> Self {
        preference
            .backend()
            .map_or(Self::Auto, |backend| Self::Fixed { backend })
    }
}

impl BackendChoice {
    /// An old development preference for Builtin maps to Auto. Keep the
    /// historical record unchanged. A verified same-boot pin remains exact.
    pub fn preference(self) -> BackendPreference {
        match self {
            Self::Auto
            | Self::Fixed {
                backend: NativeBackend::Builtin,
            } => BackendPreference::Auto,
            Self::Fixed {
                backend: NativeBackend::Kmod,
            } => BackendPreference::Kmod,
            Self::Fixed {
                backend: NativeBackend::Kpm,
            } => BackendPreference::Kpm,
            Self::Fixed {
                backend: NativeBackend::Zygisk,
            } => BackendPreference::Zygisk,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZygiskChoiceWarning {
    ProcessInjectionV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendChoiceRequest<T = BackendChoice> {
    pub expected_revision: u64,
    pub choice: T,
    pub acknowledged_warning: Option<ZygiskChoiceWarning>,
}

pub type BackendPreferenceRequest = BackendChoiceRequest<BackendPreference>;

impl<T> BackendChoiceRequest<T> {
    pub fn map_choice<R>(self, convert: impl FnOnce(T) -> R) -> BackendChoiceRequest<R> {
        BackendChoiceRequest {
            expected_revision: self.expected_revision,
            choice: convert(self.choice),
            acknowledged_warning: self.acknowledged_warning,
        }
    }
}

impl From<BackendPreferenceRequest> for BackendChoiceRequest {
    fn from(request: BackendPreferenceRequest) -> Self {
        request.map_choice(Into::into)
    }
}

impl BackendChoiceRequest {
    pub fn validate(&self) -> Result<(), &'static str> {
        match (self.choice, self.acknowledged_warning) {
            (
                BackendChoice::Fixed {
                    backend: NativeBackend::Zygisk,
                },
                Some(ZygiskChoiceWarning::ProcessInjectionV1),
            ) => Ok(()),
            (
                BackendChoice::Fixed {
                    backend: NativeBackend::Zygisk,
                },
                None,
            ) => Err("zygisk_injection_warning_required"),
            (_, None) => Ok(()),
            (_, Some(_)) => Err("unexpected_zygisk_warning_acknowledgement"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendChoiceStage {
    Current,
    BuiltinOverride,
    PendingRestart,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendChoiceStatus {
    pub migration_offer: Option<BackendMigrationOffer>,
    pub revision: u64,
    pub operation: Option<OperationId>,
    pub desired: BackendPreference,
    pub requested_in_boot: Option<String>,
}

impl BackendChoiceStatus {
    /// Delivery, next-boot status and available UI actions are projections,
    /// not separately mutable preferences.
    pub fn stage(&self, native: &crate::NativeRuntime) -> BackendChoiceStage {
        use BackendChoiceStage::*;
        match (self.desired.backend(), native.applied()) {
            (Some(wanted), Some(active)) if wanted == active => Current,
            (None, Some(active)) if active != NativeBackend::Zygisk => Current,
            (Some(_), Some(NativeBackend::Builtin)) => BuiltinOverride,
            _ if self
                .requested_in_boot
                .as_ref()
                .is_some_and(|id| native.boot.as_ref().is_some_and(|boot| &boot.boot_id == id)) =>
            {
                PendingRestart
            }
            _ => Unverified,
        }
    }

    pub fn options(&self, native: &crate::NativeRuntime) -> &'static [BackendPreference] {
        match native.selected() {
            // Leave a Core-authorized recipient in one reboot. The writer
            // checks a fixed kernel destination before touching discovery.
            Some(NativeBackend::Zygisk)
                if self.desired == BackendPreference::Zygisk
                    && native.receiver().is_some_and(|r| {
                        r.implementation.mode == crate::SelectionMode::Authorized
                    }) =>
            {
                &[
                    BackendPreference::Auto,
                    BackendPreference::Kmod,
                    BackendPreference::Kpm,
                ]
            }
            Some(NativeBackend::Zygisk) => &[],
            // A built-in kernel never accepts a competing load.
            Some(NativeBackend::Builtin) if self.desired == BackendPreference::Auto => &[],
            Some(NativeBackend::Builtin) => &[BackendPreference::Auto],
            _ => &BackendPreference::OPTIONS,
        }
    }

    /// The local picker also checks the actual intended family on next boot.
    pub fn capacity_backends(&self, native: &crate::NativeRuntime) -> Vec<NativeBackend> {
        let mut families: Vec<_> = native.selected().into_iter().collect();
        if let Some(backend) = self.desired.backend()
            && !families.contains(&backend)
        {
            families.push(backend);
        }
        families
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendMigrationOffer {
    pub source_commit: String,
    pub target: BackendChoice,
    pub displayed: bool,
    pub kept: bool,
    pub operation: Option<OperationId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorized_zygisk_can_exit_directly_to_either_kernel_or_auto() {
        use crate::{NativeRuntime, NativeSelection, SelectionMode};
        let mut native = NativeRuntime::default();
        let mut status = BackendChoiceStatus {
            desired: BackendPreference::Zygisk,
            requested_in_boot: None,
            migration_offer: None,
            operation: None,
            revision: 3,
        };
        let legacy = NativeSelection {
            backend: NativeBackend::Zygisk,
            mode: SelectionMode::Adopted,
            filesystem_hiding: None,
        };
        native.bind(Some(legacy));
        assert!(status.options(&native).is_empty());
        native.bind(Some(NativeSelection {
            mode: SelectionMode::Authorized,
            ..legacy
        }));
        let exits = [
            BackendPreference::Auto,
            BackendPreference::Kmod,
            BackendPreference::Kpm,
        ];
        assert_eq!(status.options(&native), exits);
        for choice in exits {
            status.desired = choice;
            assert!(status.options(&native).is_empty());
        }
    }

    #[test]
    fn client_preferences_exclude_builtin_and_durable_pins_roundtrip() {
        for choice in BackendPreference::OPTIONS {
            let request = BackendPreferenceRequest {
                expected_revision: 3,
                choice,
                acknowledged_warning: (choice == BackendPreference::Zygisk)
                    .then_some(ZygiskChoiceWarning::ProcessInjectionV1),
            };
            let encoded = serde_json::to_vec(&request).unwrap();
            assert_eq!(
                serde_json::from_slice::<BackendPreferenceRequest>(&encoded).unwrap(),
                request
            );
            let held = BackendChoiceRequest::from(request);
            held.validate().unwrap();
            assert_eq!(held.choice.preference(), choice);
        }
        let builtin = BackendChoiceRequest {
            expected_revision: 3,
            choice: BackendChoice::Fixed {
                backend: NativeBackend::Builtin,
            },
            acknowledged_warning: None,
        };
        let old = serde_json::to_vec(&builtin).unwrap();
        assert_eq!(
            serde_json::from_slice::<BackendChoiceRequest>(&old).unwrap(),
            builtin
        );
        assert!(serde_json::from_slice::<BackendPreferenceRequest>(&old).is_err());
        assert!(serde_json::from_str::<BackendPreference>(r#""builtin""#).is_err());
        assert_eq!(builtin.choice.preference(), BackendPreference::Auto);
    }

    #[test]
    fn injection_warning_is_specific_to_an_explicit_zygisk_choice() {
        for choice in [
            BackendChoice::Auto,
            BackendChoice::Fixed {
                backend: NativeBackend::Builtin,
            },
            BackendChoice::Fixed {
                backend: NativeBackend::Kmod,
            },
            BackendChoice::Fixed {
                backend: NativeBackend::Kpm,
            },
            BackendChoice::Fixed {
                backend: NativeBackend::Zygisk,
            },
        ] {
            for warning in [None, Some(ZygiskChoiceWarning::ProcessInjectionV1)] {
                let request = BackendChoiceRequest {
                    expected_revision: 0,
                    choice,
                    acknowledged_warning: warning,
                };
                assert_eq!(
                    request.validate().is_ok(),
                    matches!(
                        choice,
                        BackendChoice::Fixed {
                            backend: NativeBackend::Zygisk
                        }
                    ) == warning.is_some()
                );
                assert_eq!(
                    serde_json::from_slice::<BackendChoiceRequest>(
                        &serde_json::to_vec(&request).unwrap()
                    )
                    .unwrap(),
                    request
                );
            }
        }
    }
}
