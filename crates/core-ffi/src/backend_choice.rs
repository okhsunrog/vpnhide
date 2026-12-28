//! Typed device-local intent; no private journal or root engine linked into APK.
use crate::CoreNativeBackend;
use vpnhide_core_rpc as rpc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreBackendPreference {
    Auto,
    Kmod,
    Kpm,
    Zygisk,
}

impl From<CoreBackendPreference> for rpc::BackendPreference {
    fn from(value: CoreBackendPreference) -> Self {
        match value {
            CoreBackendPreference::Auto => Self::Auto,
            CoreBackendPreference::Kmod => Self::Kmod,
            CoreBackendPreference::Kpm => Self::Kpm,
            CoreBackendPreference::Zygisk => Self::Zygisk,
        }
    }
}
impl From<rpc::BackendPreference> for CoreBackendPreference {
    fn from(value: rpc::BackendPreference) -> Self {
        match value {
            rpc::BackendPreference::Auto => Self::Auto,
            rpc::BackendPreference::Kmod => Self::Kmod,
            rpc::BackendPreference::Kpm => Self::Kpm,
            rpc::BackendPreference::Zygisk => Self::Zygisk,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreZygiskChoiceWarning {
    ProcessInjectionV1,
}
impl From<CoreZygiskChoiceWarning> for rpc::ZygiskChoiceWarning {
    fn from(value: CoreZygiskChoiceWarning) -> Self {
        match value {
            CoreZygiskChoiceWarning::ProcessInjectionV1 => Self::ProcessInjectionV1,
        }
    }
}
impl From<rpc::ZygiskChoiceWarning> for CoreZygiskChoiceWarning {
    fn from(value: rpc::ZygiskChoiceWarning) -> Self {
        match value {
            rpc::ZygiskChoiceWarning::ProcessInjectionV1 => Self::ProcessInjectionV1,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreBackendChoiceRequest {
    pub expected_revision: u64,
    pub choice: CoreBackendPreference,
    pub acknowledged_warning: Option<CoreZygiskChoiceWarning>,
}
impl From<CoreBackendChoiceRequest> for rpc::BackendPreferenceRequest {
    fn from(value: CoreBackendChoiceRequest) -> Self {
        Self {
            expected_revision: value.expected_revision,
            choice: value.choice.into(),
            acknowledged_warning: value.acknowledged_warning.map(Into::into),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreBackendChoiceStage {
    Current,
    BuiltinOverride,
    PendingRestart,
    Unverified,
}
impl From<rpc::BackendChoiceStage> for CoreBackendChoiceStage {
    fn from(value: rpc::BackendChoiceStage) -> Self {
        match value {
            rpc::BackendChoiceStage::Current => Self::Current,
            rpc::BackendChoiceStage::BuiltinOverride => Self::BuiltinOverride,
            rpc::BackendChoiceStage::PendingRestart => Self::PendingRestart,
            rpc::BackendChoiceStage::Unverified => Self::Unverified,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreBackendChoiceStatus {
    pub migration_offer: Option<CoreBackendMigrationOffer>,
    pub revision: u64,
    pub operation: Option<u64>,
    pub desired: CoreBackendPreference,
    pub requested_in_boot: Option<String>,
    pub effective: Option<CoreNativeBackend>,
    pub capacity_backends: Vec<CoreNativeBackend>,
    pub stage: CoreBackendChoiceStage,
    pub options: Vec<CoreBackendPreference>,
}
impl CoreBackendChoiceStatus {
    pub(crate) fn from_intent(
        value: rpc::BackendChoiceStatus,
        native: &rpc::NativeRuntime,
    ) -> Self {
        Self {
            stage: value.stage(native).into(),
            options: value
                .options(native)
                .iter()
                .copied()
                .map(Into::into)
                .collect(),
            effective: native.applied().map(Into::into),
            capacity_backends: value
                .capacity_backends(native)
                .into_iter()
                .map(Into::into)
                .collect(),
            migration_offer: value.migration_offer.map(|offer| {
                CoreBackendMigrationOffer::from_intent(offer, value.operation.is_none())
            }),
            revision: value.revision,
            operation: value.operation.map(|op| op.0),
            desired: value.desired.into(),
            requested_in_boot: value.requested_in_boot,
        }
    }
}

#[uniffi::export]
pub fn backend_choice_request_confirmed(
    status: CoreBackendChoiceStatus,
    operation: u64,
    request: CoreBackendChoiceRequest,
) -> bool {
    let valid =
        rpc::BackendChoiceRequest::from(rpc::BackendPreferenceRequest::from(request.clone()))
            .validate()
            .is_ok();
    valid
        && status.operation == Some(operation)
        && request.expected_revision.checked_add(1) == Some(status.revision)
        && status.desired == request.choice
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreMigrationKind {
    ManagedUpgrade,
    StandaloneChoice,
    ZygiskConsent,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreBackendMigrationOffer {
    pub kind: CoreMigrationKind,
    pub source_commit: String,
    pub target: CoreBackendPreference,
    pub displayed: bool,
    pub kept: bool,
    pub operation: Option<u64>,
}
impl CoreBackendMigrationOffer {
    fn from_intent(value: rpc::BackendMigrationOffer, first_choice: bool) -> Self {
        // A managed upgrade already has a confirmed choice. For a standalone
        // installation, dismissing the offer can never authorize injection.
        let target = value.target.preference().into();
        let kind = match (first_choice, target) {
            (false, _) => CoreMigrationKind::ManagedUpgrade,
            (true, CoreBackendPreference::Zygisk) => CoreMigrationKind::ZygiskConsent,
            (true, _) => CoreMigrationKind::StandaloneChoice,
        };
        Self {
            kind,
            source_commit: value.source_commit,
            target,
            displayed: value.displayed,
            kept: value.kept,
            operation: value.operation.map(|op| op.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeping_standalone_zygisk_is_an_explicit_choice_not_an_acknowledgement() {
        use rpc::NativeBackend::{Kmod, Kpm, Zygisk};
        for (previous, target, expected) in [
            (None, Kmod, CoreMigrationKind::StandaloneChoice),
            (None, Kpm, CoreMigrationKind::StandaloneChoice),
            (None, Zygisk, CoreMigrationKind::ZygiskConsent),
            (
                Some(rpc::OperationId(5)),
                Kmod,
                CoreMigrationKind::ManagedUpgrade,
            ),
        ] {
            let status = rpc::BackendChoiceStatus {
                operation: previous,
                revision: u64::from(previous.is_some()),
                desired: if previous.is_some() {
                    rpc::BackendPreference::Zygisk
                } else {
                    rpc::BackendPreference::Auto
                },
                requested_in_boot: None,
                migration_offer: Some(rpc::BackendMigrationOffer {
                    target: rpc::BackendChoice::Fixed { backend: target },
                    source_commit: "a".repeat(40),
                    displayed: true,
                    kept: false,
                    operation: Some(rpc::OperationId(7)),
                }),
            };
            let rendered =
                CoreBackendChoiceStatus::from_intent(status, &rpc::NativeRuntime::default());
            assert_eq!(rendered.migration_offer.unwrap().kind, expected);
        }
    }
}
