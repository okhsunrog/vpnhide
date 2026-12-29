//! Closed app commands and channel-tagged publications. No domain payload crosses
//! UniFFI as serialized text: malformed command shapes are unrepresentable in Kotlin.
use crate::types::*;
use vpnhide_core_client::{ClientError, ClientReply};
use vpnhide_core_rpc as rpc;

/// Availability is computed from the same core policy as command admission.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreRecoveryAccess {
    pub repair: Option<String>,
    pub set_superkey: Option<String>,
    pub clear_superkey: Option<String>,
    pub cleanup: Option<String>,
    pub full_reset: Option<String>,
}
impl From<&rpc::StateSnapshot> for CoreRecoveryAccess {
    fn from(state: &rpc::StateSnapshot) -> Self {
        use rpc::recovery::{RecoveryAction as A, refusal};
        let reason = |a| refusal(state, a).map(str::to_owned);
        Self {
            repair: reason(A::Repair),
            set_superkey: reason(A::SetSuperkey),
            clear_superkey: reason(A::ClearSuperkey),
            cleanup: reason(A::Cleanup),
            full_reset: reason(A::FullReset),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StateReply {
    pub connection_generation: u64,
    pub state: CorePublication,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CorePublication {
    pub core_build: Option<String>,
    pub backend_choice: Option<crate::CoreBackendChoiceStatus>,
    pub maintenance: Option<crate::CoreMaintenanceStatus>,
    pub attachment_evidence: crate::CoreAttachmentEvidence,
    pub zygisk_lifecycle: Option<crate::CoreZygiskLifecycle>,
    pub zygisk_revocation: Option<crate::CoreZygiskRevocationStatus>,
    pub autonomous_diagnostics: Option<crate::CoreDiagnosticRun>,
    pub autonomous_assessment: Option<crate::CoreDiagnosticAssessment>,
    pub recovery: CoreRecoveryAccess,
    pub startup_error: Option<String>,
    pub storage_fault: Option<String>,
    pub epoch: u64,
    pub revision: u64,
    pub config_revision: u64,
    pub config: Option<CoreCanonicalConfig>,
    pub operations_in_flight: Vec<u64>,
    pub mutation_held: bool,
    pub can_save: bool,
    pub native_view: crate::CoreNativeReadModel,
    pub debug_lease: bool,
    pub debug_leases: Vec<CoreDebugLease>,
    pub operations: Vec<CoreOperationRecord>,
    pub ports_runtime: crate::CorePortsRuntime,
    pub held_resources: Vec<CoreConfigPhase>,
}
impl From<ClientReply<rpc::Published>> for StateReply {
    fn from(reply: ClientReply<rpc::Published>) -> Self {
        let rpc::Published {
            epoch,
            revision,
            snapshot,
        } = reply.value;
        let recovery = CoreRecoveryAccess::from(&snapshot);
        let can_save = rpc::recovery::allows_save(&snapshot);
        let attachment_evidence =
            rpc::attachment_policy::AttachmentEvidence::from(&snapshot).into();
        let native_view = snapshot.native_view();
        let rpc::StateSnapshot {
            backend_choice,
            maintenance,
            autonomous_diagnostics,
            autonomous_assessment,
            startup_error,
            storage_fault,
            config,
            config_revision,
            operations_in_flight,
            mutation_held,
            debug_lease,
            debug_leases,
            operations,
            runtime,
            held_resources,
            maintenance_guard: _, // Projected through CoreRecoveryAccess above.
        } = snapshot;
        Self {
            connection_generation: reply.generation,
            state: CorePublication {
                core_build: reply.core_build.as_deref().map(str::to_owned),
                backend_choice: backend_choice.map(|choice| {
                    crate::CoreBackendChoiceStatus::from_intent(choice, &runtime.native)
                }),
                maintenance: maintenance.map(Into::into),
                attachment_evidence,
                zygisk_lifecycle: runtime.native.zygisk_lifecycle.map(Into::into),
                zygisk_revocation: runtime.native.zygisk_revocation.map(Into::into),
                autonomous_diagnostics: autonomous_diagnostics.map(Into::into),
                autonomous_assessment: autonomous_assessment.map(Into::into),
                recovery,
                startup_error,
                storage_fault,
                epoch,
                revision,
                config_revision,
                config: config.map(Into::into),
                operations_in_flight: operations_in_flight.into_iter().map(|op| op.0).collect(),
                mutation_held,
                can_save,
                native_view: native_view.into(),
                debug_lease,
                debug_leases: debug_leases.into_iter().map(Into::into).collect(),
                operations: operations.into_iter().map(Into::into).collect(),
                ports_runtime: runtime.ports.into(),
                held_resources: held_resources.into_iter().map(Into::into).collect(),
            },
        }
    }
}

/// A batch's element type intentionally cannot contain another batch or a whole import.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreFieldEdit {
    Toggle {
        field: CoreConfigToggle,
        enabled: bool,
    },
    SettingSet {
        field: CoreConfigSetField,
        values: Vec<String>,
    },
    App {
        pkg: String,
        field: CoreConfigAppField,
        value: CoreAppConfig,
    },
    RemoveApp {
        pkg: String,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEdit {
    Batch { edits: Vec<CoreFieldEdit> },
    Replace { config: CoreCanonicalConfig },
}
impl From<CoreFieldEdit> for rpc::ConfigEdit {
    fn from(value: CoreFieldEdit) -> Self {
        match value {
            CoreFieldEdit::Toggle { field, enabled } => Self::Toggle {
                field: field.into(),
                enabled,
            },
            CoreFieldEdit::SettingSet { field, values } => Self::SettingSet {
                field: field.into(),
                values: values.into_iter().collect(),
            },
            CoreFieldEdit::App { pkg, field, value } => Self::App {
                pkg,
                field: field.into(),
                value: value.into(),
            },
            CoreFieldEdit::RemoveApp { pkg } => Self::RemoveApp { pkg },
        }
    }
}
impl From<CoreEdit> for rpc::ConfigEdit {
    fn from(value: CoreEdit) -> Self {
        match value {
            CoreEdit::Batch { edits } => Self::Batch {
                edits: edits.into_iter().map(Into::into).collect(),
            },
            CoreEdit::Replace { config } => Self::Replace {
                config: config.into(),
            },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreCommand {
    AcknowledgeBackendOffer {
        base_revision: u64,
        source_commit: String,
        keep: bool,
    },
    StageBackendChoice {
        base_revision: u64,
        request: crate::CoreBackendChoiceRequest,
    },
    StageCoreReplacement {
        base_revision: u64,
        request: crate::CoreReplacementRequest,
    },
    RecoverActivation {
        base_revision: u64,
    },
    SetSuperkey {
        base_revision: u64,
        remember: bool,
        superkey: String,
    },
    ClearSuperkey {
        base_revision: u64,
    },
    Import {
        base_revision: u64,
        config: CoreCanonicalConfig,
        cleanup_legacy: bool,
    },
    MigrateLegacy {
        base_revision: u64,
        mode: CoreLegacyImportMode,
    },
    CleanupLegacy,
    ImportLegacyTargets {
        base_revision: u64,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreLegacyImportMode {
    Merge,
    Replace,
    Bootstrap,
}
impl From<CoreLegacyImportMode> for rpc::LegacyImportMode {
    fn from(value: CoreLegacyImportMode) -> Self {
        match value {
            CoreLegacyImportMode::Merge => Self::Merge,
            CoreLegacyImportMode::Replace => Self::Replace,
            CoreLegacyImportMode::Bootstrap => Self::Bootstrap,
        }
    }
}

impl From<CoreCommand> for rpc::CoreCommand {
    fn from(value: CoreCommand) -> Self {
        match value {
            CoreCommand::AcknowledgeBackendOffer {
                base_revision,
                source_commit,
                keep,
            } => Self::AcknowledgeBackendOffer {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                source_commit,
                keep,
            },
            CoreCommand::StageBackendChoice {
                base_revision,
                request,
            } => Self::StageBackendChoice {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                request: request.into(),
            },
            CoreCommand::StageCoreReplacement {
                base_revision,
                request,
            } => Self::StageCoreReplacement {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                request: request.into(),
            },
            CoreCommand::RecoverActivation { base_revision } => Self::RecoverActivation {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
            },
            CoreCommand::SetSuperkey {
                base_revision,
                remember,
                superkey,
            } => Self::SetSuperkey {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                remember,
                superkey,
            },
            CoreCommand::ClearSuperkey { base_revision } => Self::ClearSuperkey {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
            },
            CoreCommand::Import {
                base_revision,
                config,
                cleanup_legacy,
            } => Self::Import {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                config: config.into(),
                cleanup_legacy,
            },
            CoreCommand::MigrateLegacy {
                base_revision,
                mode,
            } => Self::MigrateLegacy {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
                mode: mode.into(),
            },
            CoreCommand::CleanupLegacy => Self::CleanupLegacy,
            CoreCommand::ImportLegacyTargets { base_revision } => Self::ImportLegacyTargets {
                base: rpc::BaseRef {
                    revision: base_revision,
                },
            },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreSubmitRefusal {
    Conflict { field: String },
    IdReused,
    Expired,
    Busy,
    Unavailable,
    Rejected { reason: String },
    NativeCapacityExceeded { report: CoreNativeCapacityReport },
}
impl From<rpc::SubmitError> for CoreSubmitRefusal {
    fn from(value: rpc::SubmitError) -> Self {
        match value {
            rpc::SubmitError::Conflict { field } => Self::Conflict { field },
            rpc::SubmitError::IdReused => Self::IdReused,
            rpc::SubmitError::Expired => Self::Expired,
            rpc::SubmitError::Busy => Self::Busy,
            rpc::SubmitError::Unavailable => Self::Unavailable,
            rpc::SubmitError::Rejected { reason } => Self::Rejected { reason },
            rpc::SubmitError::NativeCapacityExceeded(report) => Self::NativeCapacityExceeded {
                report: report.into(),
            },
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SubmitReply {
    /// Durable admission only. Optional receipt/state are best-effort snapshots,
    /// not a completion barrier; observe publications and query the same op ID.
    Accepted {
        op: u64,
        record: Option<CoreOperationRecord>,
        state: Option<Box<StateReply>>,
    },
    Refused {
        reason: CoreSubmitRefusal,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OperationReply {
    pub record: Option<CoreOperationRecord>,
    pub state: Option<StateReply>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum CoreError {
    PermissionDenied {
        generation: u64,
        detail: String,
    },
    Unavailable {
        generation: u64,
        detail: String,
    },
    /// A command may have run. The caller queries its receipt; it never allocates a retry ID.
    Transport {
        generation: u64,
        detail: String,
    },
    ProtocolSkew {
        generation: u64,
        core_protocol: u32,
        app_protocol: u32,
    },
    InvalidInput {
        detail: String,
    },
    Refused {
        reason: CoreSubmitRefusal,
    },
}
impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PermissionDenied { detail, .. }
            | Self::Unavailable { detail, .. }
            | Self::Transport { detail, .. }
            | Self::InvalidInput { detail } => f.write_str(detail),
            Self::ProtocolSkew {
                core_protocol,
                app_protocol,
                ..
            } => write!(f, "protocol skew: core={core_protocol}, app={app_protocol}"),
            Self::Refused { reason } => write!(f, "core refused the request: {reason:?}"),
        }
    }
}
impl std::error::Error for CoreError {}
impl From<ClientError> for CoreError {
    fn from(value: ClientError) -> Self {
        match value {
            ClientError::PermissionDenied { generation, detail } => {
                Self::PermissionDenied { generation, detail }
            }
            ClientError::Unavailable { generation, detail } => {
                Self::Unavailable { generation, detail }
            }
            ClientError::Transport { generation, detail } => Self::Transport { generation, detail },
            ClientError::ProtocolSkew {
                generation,
                core_protocol,
                app_protocol,
            } => Self::ProtocolSkew {
                generation,
                core_protocol,
                app_protocol,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreLogcatRequest {
    Start { session: u64 },
    Stop { session: u64 },
    Status,
    Ack { session: u64 },
    Discard { session: u64 },
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreLogcatError {
    Busy { running: u64 },
    UnknownSession,
    Disabled,
    Invalid { detail: String },
    Failed { detail: String },
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LogcatReply {
    Ok {
        session: Option<CoreLogcatSessionStatus>,
    },
    Refused {
        reason: CoreLogcatError,
    },
}
impl From<rpc::LogcatRecordingError> for CoreLogcatError {
    fn from(value: rpc::LogcatRecordingError) -> Self {
        match value {
            rpc::LogcatRecordingError::Busy { running } => Self::Busy { running: running.0 },
            rpc::LogcatRecordingError::UnknownSession => Self::UnknownSession,
            rpc::LogcatRecordingError::Disabled => Self::Disabled,
            rpc::LogcatRecordingError::Invalid(detail) => Self::Invalid { detail },
            rpc::LogcatRecordingError::Failed(detail) => Self::Failed { detail },
        }
    }
}

/// Completion of a scoped Save. An absent component phase is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreSaveReply {
    Saved {
        revision: u64,
        settings_changed: bool,
        native: Option<crate::CoreApplyState>,
        ports: Option<crate::CorePortsRuntime>,
    },
    Refused {
        reason: CoreSubmitRefusal,
    },
    StorageUnavailable,
    PersistenceUncertain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CoreReconcileAction {
    Repair,
    PrepareSelfTargets,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreReconcileReply {
    Complete { result: CoreSaveReply },
    RecoveryRequired { command: Box<CoreCommand> },
}

impl From<Result<rpc::SaveResult, rpc::SaveError>> for CoreSaveReply {
    fn from(value: Result<rpc::SaveResult, rpc::SaveError>) -> Self {
        match value {
            Ok(result) => CoreSaveReply::Saved {
                revision: result.revision,
                settings_changed: result.settings_changed,
                native: result.native.map(Into::into),
                ports: result.ports.map(Into::into),
            },
            Err(rpc::SaveError::Refused(error)) => CoreSaveReply::Refused {
                reason: error.into(),
            },
            Err(rpc::SaveError::StorageUnavailable) => CoreSaveReply::StorageUnavailable,
            Err(rpc::SaveError::PersistenceUncertain) => CoreSaveReply::PersistenceUncertain,
        }
    }
}
