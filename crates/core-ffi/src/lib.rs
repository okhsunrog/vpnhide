//! Typed UniFFI facade over the app's single persistent transport connection.
//! Core owns commands and recovery; Kotlin owns one fenced state publisher.
use std::sync::Arc;
use vpnhide_core_client::CoreClient;
use vpnhide_core_rpc as rpc;
uniffi::setup_scaffolding!();
mod api;
mod automatic_apps;
pub use automatic_apps::*;
mod backend_choice;
pub use backend_choice::*;
mod package_inventory;
pub use package_inventory::*;
mod probe_frames;
pub use probe_frames::*;
mod maintenance;
pub use maintenance::*;
mod updates;
pub use updates::*;
mod telemetry;
pub use telemetry::*;
mod attachment_policy;
pub use attachment_policy::*;
mod port_policy;
pub use port_policy::*;
mod framework;
mod ports_fixture;
pub use framework::*;
mod autonomous;
pub use autonomous::*;
mod native_lifecycle;
pub use native_lifecycle::*;
mod config_preview;
mod selection_evidence;
mod selection_preview;
pub use selection_evidence::*;
pub use selection_preview::*;
mod migration;
pub use config_preview::*;
mod policy;
pub use migration::*;
mod native_status;
pub use native_status::*;
mod types;
pub use api::*;
pub use policy::*;
pub use types::*;

#[derive(uniffi::Object)]
pub struct CoreSession {
    client: Arc<CoreClient>,
}

#[uniffi::export(async_runtime = "tokio")]
impl CoreSession {
    #[uniffi::constructor]
    pub fn new(socket_path: String) -> Arc<Self> {
        Arc::new(Self {
            client: CoreClient::connect(socket_path),
        })
    }

    pub async fn read_state(&self) -> Result<StateReply, CoreError> {
        self.await_state(0, 0).await
    }
    pub async fn await_state(&self, epoch: u64, revision: u64) -> Result<StateReply, CoreError> {
        Ok(self
            .client
            .state_since_tagged(epoch, revision)
            .await?
            .into())
    }
    pub async fn save_fields(
        &self,
        epoch: u64,
        base_revision: u64,
        edits: Vec<CoreFieldEdit>,
    ) -> Result<CoreSaveReply, CoreError> {
        let request = rpc::SaveRequest {
            epoch,
            base: rpc::BaseRef {
                revision: base_revision,
            },
            edit: CoreEdit::Batch { edits }.into(),
        };
        Ok(self.client.save(request).await?.into())
    }

    pub async fn remove_vpn_hide(
        &self,
        epoch: u64,
        base_revision: u64,
    ) -> Result<CoreRemovalResult, CoreError> {
        let base = rpc::BaseRef {
            revision: base_revision,
        };
        Ok(self.client.remove_vpn_hide(epoch, base).await?.into())
    }

    pub async fn reconcile_policy(
        &self,
        epoch: u64,
        base_revision: u64,
        action: CoreReconcileAction,
    ) -> Result<CoreReconcileReply, CoreError> {
        let request = rpc::ReconcileRequest {
            epoch,
            base: rpc::BaseRef {
                revision: base_revision,
            },
            action: match action {
                CoreReconcileAction::Repair => rpc::ReconcileAction::Repair,
                CoreReconcileAction::PrepareSelfTargets => rpc::ReconcileAction::PrepareSelfTargets,
            },
        };
        let result = match self.client.reconcile_policy(request).await? {
            Ok(rpc::ReconcileOutcome::Complete(result)) => Ok(*result),
            Err(error) => Err(error),
            Ok(rpc::ReconcileOutcome::RecoveryRequired) => {
                let command = match action {
                    CoreReconcileAction::Repair => CoreCommand::RecoverActivation { base_revision },
                    CoreReconcileAction::PrepareSelfTargets => {
                        CoreCommand::ImportLegacyTargets { base_revision }
                    }
                };
                return Ok(CoreReconcileReply::RecoveryRequired {
                    command: Box::new(command),
                });
            }
        };
        Ok(CoreReconcileReply::Complete {
            result: result.into(),
        })
    }

    pub async fn read_settled_state(&self) -> Result<StateReply, CoreError> {
        self.client
            .writer_barrier()
            .await?
            .map_err(|error| CoreError::Refused {
                reason: error.into(),
            })?;
        self.read_state().await
    }
    pub async fn allocate_operation_id(&self) -> Result<u64, CoreError> {
        self.client
            .allocate_operation_id()
            .await?
            .map(|id| id.0)
            .map_err(|error| CoreError::Refused {
                reason: error.into(),
            })
    }
    pub async fn submit_command(
        &self,
        op: u64,
        command: CoreCommand,
    ) -> Result<SubmitReply, CoreError> {
        if op == 0 {
            return Err(CoreError::InvalidInput {
                detail: "operation ID must be allocated by core".into(),
            });
        }
        match self
            .client
            .submit_command(rpc::OperationId(op), command.into())
            .await?
        {
            Ok(accepted) => Ok(SubmitReply::Accepted {
                op: accepted.op.0,
                // Accepted work remains accepted even if these optional reads disconnect.
                record: self
                    .client
                    .get_operation(accepted.op)
                    .await
                    .ok()
                    .flatten()
                    .map(Into::into),
                state: self.read_state().await.ok().map(Box::new),
            }),
            Err(error) => Ok(SubmitReply::Refused {
                reason: error.into(),
            }),
        }
    }
    pub async fn operation(&self, op: u64) -> Result<OperationReply, CoreError> {
        Ok(OperationReply {
            record: self
                .client
                .get_operation(rpc::OperationId(op))
                .await?
                .map(Into::into),
            state: self.read_state().await.ok(),
        })
    }
    pub async fn collect_diagnostics(
        &self,
        request: CoreDiagnosticsRequest,
    ) -> Result<CoreDiagnosticsReport, CoreError> {
        Ok(self
            .client
            .collect_diagnostics(request.into())
            .await?
            .into())
    }
    pub async fn acquire_debug_lease(
        &self,
        id: u64,
        owner: CoreDebugLeaseOwner,
    ) -> Result<(), CoreError> {
        self.client
            .acquire_debug_lease(rpc::DebugLeaseId(id), owner.into())
            .await?
            .map_err(|error| CoreError::Refused {
                reason: error.into(),
            })
    }
    pub async fn release_debug_lease(&self, id: u64) -> Result<(), CoreError> {
        self.client
            .release_debug_lease(rpc::DebugLeaseId(id))
            .await?
            .map_err(|error| CoreError::Refused {
                reason: error.into(),
            })
    }
    pub async fn logcat_recording(
        &self,
        request: CoreLogcatRequest,
    ) -> Result<LogcatReply, CoreError> {
        let outcome = match request {
            CoreLogcatRequest::Status => {
                return Ok(LogcatReply::Ok {
                    session: self.client.logcat_recording_status().await?.map(Into::into),
                });
            }
            CoreLogcatRequest::Start { session } => {
                self.client
                    .start_logcat_recording(rpc::LogcatSessionId(session))
                    .await?
            }
            CoreLogcatRequest::Stop { session } => {
                self.client
                    .stop_logcat_recording(rpc::LogcatSessionId(session))
                    .await?
            }
            CoreLogcatRequest::Ack { session } => {
                self.client
                    .ack_logcat_recording(rpc::LogcatSessionId(session))
                    .await?
            }
            CoreLogcatRequest::Discard { session } => {
                return Ok(
                    match self
                        .client
                        .discard_logcat_recording(rpc::LogcatSessionId(session))
                        .await?
                    {
                        Ok(()) => LogcatReply::Ok { session: None },
                        Err(error) => LogcatReply::Refused {
                            reason: error.into(),
                        },
                    },
                );
            }
        };
        Ok(match outcome {
            Ok(session) => LogcatReply::Ok {
                session: Some(session.into()),
            },
            Err(error) => LogcatReply::Refused {
                reason: error.into(),
            },
        })
    }
}
