//! Private durable command journal.
//!
//! Separate from the LSPosed-facing canonical config file. This store preserves
//! operation identity, recovery inputs, phase progress, outcomes, and the
//! config-revision counter across daemon restarts so recovery can fence
//! unresolved work instead of inventing completion or replaying effects.
//!
//! # Durability rule
//!
//! Evidence is synced to disk **before** an external effect is dispatched, and
//! again after each phase settles. A crash between intent and completion leaves
//! a `Running` or `Unknown` record that restart recovery turns into durable
//! uncertainty — never a blind re-dispatch.
//!
//! # Retention
//!
//! All terminal receipts are capped (`retain_settled`), with one pinned debug
//! restoration receipt. Expired Unknown receipts retain a bounded resource hold
//! and at most one canonical admission proof, without retaining old requests.
//! Core issues monotonic identities; pruning advances a durable expiry floor,
//! avoiding permanent random-ID tombstones. Explicit repair remains admissible
//! at the retention bound; retained receipts are checked before expiry.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::native_boot::LoadableKernelBackend;
use serde::{Deserialize, Serialize};
#[cfg(test)]
use vpnhide_core_rpc::PhaseRecord;
use vpnhide_core_rpc::{
    BaseRef, CanonicalConfig, ConfigEdit, ConfigPhase, NativeBackend, OperationId, OperationRecord,
    PhaseOutcome,
};

/// Production path of the private journal (root-owned, not LSPosed-readable by design).
pub const DEFAULT_JOURNAL_PATH: &str = "/data/adb/vpnhide/core/operations.json";

/// Env override so the dev sandbox never touches the production journal.
pub const JOURNAL_PATH_ENV: &str = "VPNHIDE_JOURNAL_PATH";

pub mod backend_choice;
pub mod preflight;
pub mod projection_bootstrap;
mod receipt;
pub use receipt::ReceiptValue;
pub mod revocation;
#[cfg(test)]
pub(crate) mod selection_evidence_tests;

const JOURNAL_VERSION: u32 = vpnhide_build_contract::JOURNAL_VERSION;

/// Default number of terminal receipts to keep, including Unknown.
pub const DEFAULT_RETAIN_SETTLED: usize = 64;

/// Resolve the journal path from the environment.
///
/// Priority: `VPNHIDE_JOURNAL_PATH` → beside `VPNHIDE_CONFIG_PATH` (dev sandbox /
/// host tests) → production default. Colocating with an isolated config keeps the
/// sandbox from writing `/data/adb/...` while production still uses the private path.
pub fn journal_path_from_env() -> PathBuf {
    match std::env::var(JOURNAL_PATH_ENV) {
        Ok(p) if !p.is_empty() => return PathBuf::from(p),
        _ => {}
    }
    match std::env::var(crate::config_file::CONFIG_PATH_ENV) {
        Ok(config) if !config.is_empty() => {
            PathBuf::from(config).with_file_name("core_operations.json")
        }
        _ => PathBuf::from(DEFAULT_JOURNAL_PATH),
    }
}

/// One accepted operation as stored for dedupe and recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    #[serde(default)]
    pub maintenance: Option<crate::maintenance::MaintenancePlan>,
    #[serde(default)]
    pub maintenance_report: Option<crate::maintenance::MaintenanceReport>,
    /// Actual admission revisions and write set, independent of a stale client base.
    #[serde(default)]
    pub admission: Option<Admission>,
    /// Non-secret command identity. Secret payloads are deliberately never durable.
    #[serde(default)]
    pub command: Option<CommandIntent>,
    /// A later explicit desired-state repair replaced this entry's held resources.
    /// The original Unknown receipt is retained unchanged.
    #[serde(default)]
    pub superseded_by: Option<OperationId>,
    #[serde(default)]
    pub superseded_phases: Vec<ConfigPhase>,
    /// Once uncertainty was returned/recovered as terminal, later desired-state
    /// writes cannot retroactively turn that historical receipt into success/failure.
    #[serde(default)]
    pub finalized_unknown: bool,
    pub base: BaseRef,
    /// Only entries written by schemas 1–22 carry this historical input.
    #[serde(default, rename = "edit", skip_serializing_if = "Option::is_none")]
    pub legacy_edit: Option<ReceiptValue<ConfigEdit>>,
    /// Full while needed for recovery or a grant. A terminal fingerprint
    /// permits comparison only. Missing evidence cannot confirm a write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<ReceiptValue<CanonicalConfig>>,
    /// Exact delivery intent, synced before Native dispatch. Older entries have no
    /// trustworthy Native evidence and remain Unknown after an interrupted write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_intent: Option<NativeIntent>,
    pub record: OperationRecord,
}

impl JournalEntry {
    pub(crate) fn is_revocation_only_repair(&self) -> bool {
        self.is_activation_recovery()
            && self.candidate.is_none()
            && self.native_intent.is_none()
            && self.record.phases.len() == 1
            && self.record.phases[0].phase == ConfigPhase::Native
            && self
                .admission
                .as_ref()
                .is_some_and(|a| a.from_revision == a.commit_revision && a.writes.is_empty())
    }

    pub fn held_phases(&self) -> Vec<ConfigPhase> {
        if self.superseded_by.is_some() || self.record.settled != Some(PhaseOutcome::Unknown) {
            return Vec::new();
        }
        let unresolved: Vec<_> = self
            .record
            .phases
            .iter()
            .filter(|phase| {
                matches!(
                    phase.outcome,
                    PhaseOutcome::Unknown | PhaseOutcome::Running | PhaseOutcome::NotAttempted
                )
            })
            .map(|phase| phase.phase)
            .collect();
        let phases = if unresolved.is_empty() {
            self.record.phases.iter().map(|phase| phase.phase).collect()
        } else {
            unresolved
        };
        phases
            .into_iter()
            .filter(|phase| !self.superseded_phases.contains(phase))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission {
    pub from_revision: u64,
    pub commit_revision: u64,
    pub writes: Vec<String>,
}

/// Bounded proof for the most recent expired uncertain canonical publication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPersist {
    pub admission: Option<Admission>,
    pub candidate: Option<CanonicalConfig>,
    pub reset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureChange {
    Acquire,
    Restore,
    RetryRestore,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandIntent {
    AdoptInstallHandoff {
        intent_sha256: String,
    },
    AcknowledgeBackendOffer {
        source_commit: String,
        keep: bool,
    },
    StageBackendChoice {
        request: vpnhide_core_rpc::BackendChoiceRequest,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<Box<crate::maintenance::zygisk_projection::bundled::PendingSwitch>>,
    },
    StageCoreReplacement {
        request_sha256: String,
    },
    /// Historical discriminator through schema 22.
    Edit,
    RecoverActivation,
    AuthorizeNative,
    Capture {
        enabled: bool,
        change: CaptureChange,
    },
    ImportSettings {
        cleanup_legacy: bool,
        request_sha256: [u8; 32],
    },
    SetSuperkey {
        remember: bool,
    },
    ClearSuperkey,
    Import {
        cleanup_legacy: bool,
    },
    MigrateLegacy {
        mode: vpnhide_core_rpc::LegacyImportMode,
    },
    CleanupLegacy,
    PrepareSelfTargets,
    FullReset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZygiskAuthorizationIntent {
    pub boot_id: String,
    pub generation: u64,
    pub directory_identity: (u64, u64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeIntent {
    pub backend: NativeBackend,
    pub wire: String,
    /// The actual recipient selected for this operation, never the current env default.
    pub zygisk_module: Option<PathBuf>,
    #[serde(default)]
    pub zygisk_authorization: Option<ZygiskAuthorizationIntent>,
}

/// Independent of receipt-ring retention. This is the latest admitted authority,
/// not evidence that publication, consumption or hook installation succeeded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZygiskAuthorityRecord {
    pub operation: OperationId,
    pub intent: NativeIntent,
}
impl ZygiskAuthorityRecord {
    pub fn reference(&self) -> Option<vpnhide_core_rpc::ZygiskAuthorizationRef> {
        use sha2::{Digest, Sha256};
        let a = self.intent.zygisk_authorization.as_ref()?;
        let envelope = vpnhide_protocol::zygisk_activation::Authorization {
            boot_id: a.boot_id.clone(),
            generation: a.generation,
            wire: self.intent.wire.clone(),
        };
        if self.intent.backend != NativeBackend::Zygisk
            || !self
                .intent
                .zygisk_module
                .as_ref()
                .is_some_and(|p| p.is_absolute())
            || a.directory_identity.1 == 0
            || self.operation.0 != a.generation
            || envelope.encode().is_none()
        {
            return None;
        }
        Some(vpnhide_core_rpc::ZygiskAuthorizationRef {
            operation: self.operation.0,
            boot_id: a.boot_id.clone(),
            generation: a.generation,
            policy_sha256: format!("{:x}", Sha256::digest(self.intent.wire.as_bytes())),
            directory_device: a.directory_identity.0,
            directory_inode: a.directory_identity.1,
        })
    }
}

/// On-disk journal document.
/// Initial activation is not an app command, but has the same before-effect
/// durability requirement. Missing completion means uncertainty, across worker
/// restarts AND reboots. Never infer completion from native_boot.json.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeStartup {
    pub boot_id: String,
    pub config_revision: u64,
    pub filesystem_hiding: bool,
    #[serde(default)]
    pub intent: Option<crate::native_boot::prepared::TransitionIntent>,
    #[serde(default)]
    pub repair_op: Option<OperationId>,
    pub completed: Option<NativeStartupResult>,
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl NativeStartup {
    fn valid(&self) -> bool {
        use crate::native_boot::prepared::TransitionAction;
        if self.boot_id.is_empty()
            || self.boot_id.len() > 128
            || self
                .completed
                .as_ref()
                .is_some_and(|r| r.status.boot_id != self.boot_id)
        {
            return false;
        }
        if self.completed.as_ref().is_some_and(|result| {
            result.status.selection_evidence.as_ref().is_some_and(|e| {
                !e.valid()
                    || e.boot_id != self.boot_id
                    || self
                        .intent
                        .as_ref()
                        .and_then(|intent| intent.selection_evidence.as_ref())
                        != Some(e)
            }) || result
                .status
                .selection_conflict
                .as_ref()
                .is_some_and(|e| !e.valid() || !e.conflicting_hints || e.boot_id != self.boot_id)
        }) {
            return false;
        }
        let Some(intent) = &self.intent else {
            return self
                .completed
                .as_ref()
                .is_none_or(|r| r.rejection.is_none());
        }; // schema 3
        if intent.boot_id != self.boot_id
            || !intent.valid_selection_evidence()
            || intent.filesystem_hiding != self.filesystem_hiding
            || (intent.retire_directory_identity.is_some() && intent.retire_zygisk.is_none())
        {
            return false;
        }
        if let Some(bundle) = &intent.bundle
            && (!bundle.valid_recipient()
                || (bundle.zygisk_recipient.is_some()
                    && intent.action != TransitionAction::Adopt(NativeBackend::Zygisk))
                || bundle.root.as_os_str().is_empty()
                || bundle.root_identity.is_some_and(|(_, inode)| inode == 0)
                || !valid_sha256(&bundle.manifest_sha256)
                || bundle
                    .manifest_file_sha256
                    .as_ref()
                    .is_some_and(|sha| !valid_sha256(sha))
                || bundle.source_commit.len() != 40
                || !bundle.source_commit.bytes().all(|b| b.is_ascii_hexdigit())
                || bundle.wire.len() > vpnhide_protocol::zygisk_activation::MAX_BYTES
                || vpnhide_protocol::parse_config(bundle.wire.as_bytes()).is_none()
                || matches!(intent.action, TransitionAction::Observe))
        {
            return false;
        }
        if self
            .completed
            .as_ref()
            .and_then(|r| r.rejection.as_ref())
            .is_some_and(|proof| !proof.valid_for(self))
        {
            return false;
        }
        if let Some(payload) = &intent.payload
            && (!matches!(intent.action, TransitionAction::Load(_))
                || payload.bytes == 0
                || payload.bytes > crate::payloads::MAX_PAYLOAD_BYTES
                || !valid_sha256(&payload.sha256)
                || payload.init_contract.is_some_and(|contract| {
                    contract != 1
                        || intent.bundle.is_none()
                        || intent.action != TransitionAction::Load(LoadableKernelBackend::Kmod)
                })
                || payload.source.as_os_str().is_empty())
        {
            return false;
        }
        true
    }

    pub fn uncertain(&self) -> bool {
        match &self.completed {
            None => true,
            Some(result) => {
                matches!(
                    result.status.outcome,
                    vpnhide_core_rpc::NativeBootOutcome::LoadFailed { .. }
                ) && !result
                    .rejection
                    .as_ref()
                    .is_some_and(|proof| proof.valid_for(self))
                    || matches!(
                        result.status.zygisk_targets,
                        vpnhide_core_rpc::ZygiskTargets::RetireFailed { .. }
                    )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeStartupResult {
    pub status: vpnhide_core_rpc::NativeBootStatus,
    pub selection: Option<crate::native_boot::Selection>,
    #[serde(default)]
    pub rejection: Option<crate::native_boot::evidence::RejectionProof>,
}

/// Bounded audit of superseded startup attempts. An unresolved attempt stays in
/// native_startup until explicit repair establishes a safe replacement boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeAttemptHistory {
    pub attempt: NativeStartup,
    pub superseded_by: Option<OperationId>,
}
pub const MAX_NATIVE_ATTEMPTS: usize = 16;
const MAX_ZYGISK_EXPOSURE_BOOTS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeLoadBudget {
    pub boot_id: String,
    pub attempted: Vec<LoadableKernelBackend>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeQuarantine {
    pub backend: LoadableKernelBackend,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projection_history: Vec<crate::maintenance::zygisk_projection::history::RetiredProjection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved_bootstraps: Vec<crate::server::projection_boot::resolution::BootstrapResolution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bootstrap_resolution:
        Option<crate::server::projection_boot::resolution::BootstrapResolution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawal_followup:
        Option<crate::maintenance::zygisk_projection::withdrawal::followup::WithdrawalFollowup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_offer: Option<vpnhide_core_rpc::BackendMigrationOffer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zygisk_withdrawal:
        Option<crate::maintenance::zygisk_projection::withdrawal::work::WithdrawalWork>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zygisk_bootstrap: Option<projection_bootstrap::ProjectionBootstrap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zygisk_projection: Option<crate::maintenance::zygisk_projection::work::ProjectionWork>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_choice: Option<backend_choice::BackendChoiceRecord>,
    #[serde(default)]
    pub native_selection_evidence: Option<vpnhide_core_rpc::NativeSelectionEvidence>,
    #[serde(default)]
    pub native_selection_conflict: Option<vpnhide_core_rpc::NativeSelectionEvidence>,
    #[serde(default)]
    pub replacement: Option<crate::maintenance::replacement::ReplacementWork>,
    #[serde(default)]
    pub zygisk_authority: Option<ZygiskAuthorityRecord>,
    /// Last exact grant observed on disk before admitting a replacement. Failed
    /// publication cannot erase the evidence required to revoke the old grant.
    #[serde(default)]
    pub prior_zygisk_authority: Option<ZygiskAuthorityRecord>,
    #[serde(default)]
    pub zygisk_revocation: Option<revocation::ZygiskRevocation>,
    pub version: u32,
    #[serde(default)]
    pub kmod_preflights: Option<preflight::PreflightLedger>,
    #[serde(default)]
    pub native_startup: Option<NativeStartup>,
    #[serde(default)]
    pub native_attempts: Vec<NativeAttemptHistory>,
    #[serde(default)]
    pub native_load_budget: Option<NativeLoadBudget>,
    #[serde(default)]
    pub native_quarantine: Vec<NativeQuarantine>,
    /// Future-process authorization may have been consumed in this boot.
    /// Receipt pruning and revocation cannot prove that those processes exited.
    #[serde(default)]
    pub zygisk_exposure_boot: Option<String>,
    /// Migration can discover multiple boot identities in retained evidence.
    /// Never let an older single marker erase a later possible exposure.
    #[serde(default)]
    pub zygisk_exposure_boots: Vec<String>,
    /// Last config revision checkpointed by a specialized operation.
    pub config_revision: u64,
    pub retain_settled: usize,
    pub operations: Vec<JournalEntry>,
    /// Legacy migration only. New journals keep this empty and advance expired_through.
    pub retired_ids: Vec<OperationId>,
    #[serde(default)]
    pub issued_through: u64,
    #[serde(default)]
    pub expired_through: u64,
    #[serde(default)]
    pub debug_leases: Vec<vpnhide_core_rpc::DebugLease>,
    #[serde(default)]
    pub debug_restore: Option<(bool, bool)>,
    #[serde(default)]
    pub debug_restore_op: Option<OperationId>,
    /// Resource uncertainty outlives receipt expiry without retaining old requests.
    #[serde(default)]
    pub expired_holds: Vec<ConfigPhase>,
    #[serde(default)]
    pub pending_persist: Option<PendingPersist>,
}

impl Default for Journal {
    fn default() -> Self {
        Journal {
            projection_history: vec![],
            resolved_bootstraps: vec![],
            bootstrap_resolution: None,
            withdrawal_followup: None,
            backend_offer: None,
            zygisk_withdrawal: None,
            zygisk_bootstrap: None,
            zygisk_projection: None,
            backend_choice: None,
            native_selection_evidence: None,
            native_selection_conflict: None,
            replacement: None,
            version: JOURNAL_VERSION,
            zygisk_authority: None,
            prior_zygisk_authority: None,
            zygisk_revocation: None,
            kmod_preflights: None,
            native_startup: None,
            native_attempts: Vec::new(),
            native_load_budget: None,
            native_quarantine: Vec::new(),
            zygisk_exposure_boot: None,
            zygisk_exposure_boots: vec![],
            config_revision: 0,
            retain_settled: DEFAULT_RETAIN_SETTLED,
            operations: Vec::new(),
            retired_ids: Vec::new(),
            issued_through: 0,
            expired_through: 0,
            debug_leases: Vec::new(),
            debug_restore: None,
            debug_restore_op: None,
            expired_holds: Vec::new(),
            pending_persist: None,
        }
    }
}

impl Journal {
    pub(crate) fn withdrawal_source<'a>(
        &'a self,
        work: &'a crate::maintenance::zygisk_projection::withdrawal::work::WithdrawalWork,
    ) -> &'a crate::maintenance::image::ImageFence {
        if let Some(replacement) = &self.replacement
            && replacement
                .withdrawn_source
                .as_ref()
                .is_some_and(|source| source.operation == work.operation)
        {
            if replacement.status.stage == vpnhide_core_rpc::CoreMaintenanceStage::Verified {
                return replacement.staged.as_ref().unwrap_or(&work.source);
            }
            return &replacement.before;
        }
        &work.source
    }
    pub(crate) fn projection_identity(
        &self,
    ) -> Option<(
        &vpnhide_artifact_model::zygisk_projection::Descriptor,
        &crate::maintenance::image::ImageFence,
        &str,
    )> {
        if let Some(source) = self
            .replacement
            .as_ref()
            .and_then(|replacement| replacement.withdrawn_source.as_ref())
        {
            return Some((&source.descriptor.published, &source.origin_source, ""));
        }
        if let Some(replacement) = &self.replacement
            && let Some(update) = &replacement.projection
        {
            if replacement.status.stage == vpnhide_core_rpc::CoreMaintenanceStage::Verified {
                return Some((
                    &update.descriptor,
                    replacement.staged.as_ref()?,
                    &replacement.boot_id,
                ));
            }
            return Some((&update.previous, &replacement.before, &replacement.boot_id));
        }
        self.zygisk_projection
            .as_ref()
            .filter(|work| work.outcome == PhaseOutcome::Confirmed)
            .map(|work| (&work.descriptor, &work.source, work.boot_id.as_str()))
    }
    pub(crate) fn owns_projection_descriptor(
        &self,
        descriptor: &vpnhide_artifact_model::zygisk_projection::Descriptor,
    ) -> bool {
        self.projection_history
            .iter()
            .any(|cycle| cycle.owns(descriptor))
            || self
                .replacement
                .as_ref()
                .and_then(|replacement| replacement.withdrawn_source.as_ref())
                .is_some_and(|source| source.history.contains(descriptor))
            || self.zygisk_projection.as_ref().is_some_and(|work| {
                work.outcome == PhaseOutcome::Confirmed && &work.descriptor == descriptor
            })
            || self
                .replacement
                .as_ref()
                .and_then(|work| work.projection.as_ref().map(|update| (work, update)))
                .is_some_and(|(work, update)| {
                    update.history.contains(descriptor)
                        || (work.status.stage == vpnhide_core_rpc::CoreMaintenanceStage::Verified
                            && &update.descriptor == descriptor)
                })
    }

    pub(crate) fn record_selection_evidence(
        &mut self,
        evidence: vpnhide_core_rpc::NativeSelectionEvidence,
    ) {
        if evidence.valid() {
            if evidence.conflicting_hints {
                self.native_selection_conflict = Some(evidence.clone());
            } else if self
                .native_selection_conflict
                .as_ref()
                .is_some_and(|previous| {
                    crate::payloads::kmi::supersedes_conflict(&evidence, previous)
                })
            {
                self.native_selection_conflict = None;
            }
            self.native_selection_evidence = Some(evidence);
        }
    }
    pub(crate) fn note_zygisk_exposure(&mut self, boot: &str) {
        self.zygisk_exposure_boot = Some(boot.into());
        if !self.zygisk_exposure_boots.iter().any(|b| b == boot) {
            self.zygisk_exposure_boots.push(boot.into());
            let extra = self
                .zygisk_exposure_boots
                .len()
                .saturating_sub(MAX_ZYGISK_EXPOSURE_BOOTS);
            self.zygisk_exposure_boots.drain(..extra);
        }
    }
    pub(crate) fn zygisk_exposed_in(&self, boot: &str) -> bool {
        self.zygisk_exposure_boot.as_deref() == Some(boot)
            || self.zygisk_exposure_boots.iter().any(|b| b == boot)
    }
    /// Lookup by operation id.
    pub fn get(&self, op: OperationId) -> Option<&JournalEntry> {
        self.operations.iter().find(|e| e.record.op == op)
    }

    pub fn get_mut(&mut self, op: OperationId) -> Option<&mut JournalEntry> {
        self.operations.iter_mut().find(|e| e.record.op == op)
    }

    pub fn is_retired(&self, op: OperationId) -> bool {
        op.0 <= self.expired_through || self.retired_ids.contains(&op)
    }

    /// Retained identities for exact readback/revocation only. Bootstrap entries
    /// are not user-policy delivery, hook installation or health evidence.
    pub(crate) fn retained_zygisk_authorities(
        &self,
    ) -> impl Iterator<Item = &ZygiskAuthorityRecord> {
        self.zygisk_authority
            .iter()
            .chain(self.prior_zygisk_authority.iter())
            .chain(
                self.resolved_bootstraps
                    .iter()
                    .map(|r| &r.observed.authority),
            )
            .chain(
                self.resolved_bootstraps
                    .iter()
                    .filter_map(|r| r.observed.previous_authority.as_ref()),
            )
            .chain(self.zygisk_bootstrap.iter().map(|work| &work.authority))
            .chain(
                self.zygisk_bootstrap
                    .iter()
                    .filter_map(|work| work.previous_authority.as_ref()),
            )
    }
    pub(crate) fn maintenance_guard(&self) -> vpnhide_core_rpc::recovery::MaintenanceGuard {
        use vpnhide_core_rpc::recovery::MaintenanceGuard;
        if self
            .replacement
            .as_ref()
            .is_some_and(|w| w.blocks_runtime())
        {
            MaintenanceGuard::Exclusive
        } else if self
            .zygisk_projection
            .as_ref()
            .is_some_and(|w| w.blocks_runtime())
            || self
                .zygisk_withdrawal
                .as_ref()
                .is_some_and(|w| w.blocks_runtime())
        {
            MaintenanceGuard::NativeUncertain
        } else if self.replacement.as_ref().is_some_and(|w| w.retained())
            || self
                .zygisk_projection
                .as_ref()
                .is_some_and(|w| w.retained())
        {
            MaintenanceGuard::Preserve
        } else {
            MaintenanceGuard::Clear
        }
    }

    /// True when any stored operation still carries unresolved uncertainty.
    pub fn has_unknown(&self) -> bool {
        self.zygisk_withdrawal
            .as_ref()
            .is_some_and(|work| work.blocks_runtime())
            || self.bootstrap_uncertain()
            || self.native_lifecycle_uncertain()
            || self
                .zygisk_projection
                .as_ref()
                .is_some_and(|work| work.blocks_runtime())
            || !self.expired_holds.is_empty()
            || self
                .operations
                .iter()
                .any(|entry| !entry.held_phases().is_empty())
    }

    pub(crate) fn previous_kernel(&self, boot: &str) -> Option<LoadableKernelBackend> {
        let attempt = self.native_startup.as_ref()?;
        if attempt.boot_id == boot || attempt.uncertain() {
            return None;
        }
        let result = attempt.completed.as_ref()?;
        let selection = result.selection?;
        if result.status.outcome != crate::native_boot::selected_outcome(selection) {
            return None;
        }
        match selection.backend {
            NativeBackend::Kpm => Some(LoadableKernelBackend::Kpm),
            NativeBackend::Kmod => Some(LoadableKernelBackend::Kmod),
            NativeBackend::Builtin | NativeBackend::Zygisk => None,
        }
    }

    pub fn native_startup_uncertain(&self) -> bool {
        self.native_startup
            .as_ref()
            .is_some_and(NativeStartup::uncertain)
    }

    #[cfg(test)]
    pub(crate) fn check_native_safety(
        &self,
        intent: &crate::native_boot::prepared::TransitionIntent,
    ) -> Result<(), String> {
        self.check_native_safety_with_withdrawal(intent, None)
    }
    pub(crate) fn check_native_safety_with_withdrawal(
        &self,
        intent: &crate::native_boot::prepared::TransitionIntent,
        proof: Option<
            &crate::maintenance::zygisk_projection::withdrawal::observation::WithdrawalBootProof,
        >,
    ) -> Result<(), String> {
        use crate::native_boot::prepared::TransitionAction;
        if !intent.valid_selection_evidence() {
            return Err("invalid selection evidence binding".into());
        }
        if intent.action == TransitionAction::Load(LoadableKernelBackend::Kmod)
            && self
                .native_selection_conflict
                .as_ref()
                .is_some_and(|previous| {
                    previous.boot_id == intent.boot_id
                        && previous.conflicting_hints
                        && intent
                            .selection_evidence
                            .as_ref()
                            .is_none_or(|e| !crate::payloads::kmi::supersedes_conflict(e, previous))
                })
        {
            return Err("retained current-boot KMI conflict requires fresh corroborated evidence before loading".into());
        }
        if self.zygisk_withdrawal.as_ref().is_some_and(|work| {
            work.retained()
                && proof.is_none_or(|proof| {
                    !proof.valid_for(work)
                        || !proof.source.same_content(self.withdrawal_source(work))
                        || proof.boot_id != intent.boot_id
                        || self.zygisk_exposed_in(&intent.boot_id)
                })
        }) && intent.action.targets_kernel()
        {
            return Err("managed withdrawal requires new-boot negative verification before kernel admission".into());
        }
        if self.bootstrap_uncertain() {
            return Err("managed bootstrap publication is uncertain".into());
        }
        if self.revocation_uncertain() {
            return Err("Zygisk authorization revocation is unresolved; reconcile it before native activation".into());
        }
        if self.preflight_uncertain() {
            return Err(
                "loader preflight outcome is unknown; native activation remains held".into(),
            );
        }
        if matches!(
            intent.action,
            TransitionAction::Load(LoadableKernelBackend::Kmod)
        ) && let Some(ledger) = &self.kmod_preflights
            && ledger.plan.boot_id == intent.boot_id
        {
            match ledger.evidence() {
                preflight::LoaderEvidence::OneSentinel { sha256 }
                    if intent.payload.as_ref().is_some_and(|p| p.sha256 == sha256) => {}
                _ => return Err(
                    "current preflight evidence does not identify one matching real-load payload"
                        .into(),
                ),
            }
        }
        if intent.action.targets_kernel()
            && (self.zygisk_exposed_in(&intent.boot_id) || intent.retire_zygisk.is_some())
        {
            return Err("Zygisk authorization may have been consumed in this boot; reboot before kernel backend activation".into());
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn check_native_attempt(
        &self,
        intent: &crate::native_boot::prepared::TransitionIntent,
        explicit: bool,
    ) -> Result<(), String> {
        self.check_native_attempt_with_withdrawal(intent, explicit, None)
    }
    pub(crate) fn check_native_attempt_with_withdrawal(
        &self,
        intent: &crate::native_boot::prepared::TransitionIntent,
        explicit: bool,
        proof: Option<
            &crate::maintenance::zygisk_projection::withdrawal::observation::WithdrawalBootProof,
        >,
    ) -> Result<(), String> {
        use crate::native_boot::prepared::TransitionAction;
        self.check_native_safety_with_withdrawal(intent, proof)?;
        if let TransitionAction::Load(backend) = intent.action {
            if intent.payload.is_none() {
                return Ok(());
            }
            if self.native_load_budget.as_ref().is_some_and(|budget| {
                budget.boot_id == intent.boot_id && budget.attempted.contains(&backend)
            }) {
                return Err(
                    "this backend was already attempted in this boot; reboot before retrying"
                        .into(),
                );
            }
            if !explicit && self.quarantined(intent) {
                return Err("previous payload activation was not confirmed; explicit RepairActivation is required".into());
            }
        }
        Ok(())
    }

    fn quarantined(&self, intent: &crate::native_boot::prepared::TransitionIntent) -> bool {
        use crate::native_boot::prepared::TransitionAction::Load;
        self.native_quarantine.iter().any(|q| {
            intent.action == Load(q.backend)
                && intent
                    .payload
                    .as_ref()
                    .is_some_and(|p| p.sha256 == q.sha256)
        })
    }

    /// A quarantine alone never authorizes fallback. Find the latest load of
    /// this family, even if another family ran between it and this boot.
    pub(crate) fn previously_refused(
        &self,
        intent: &crate::native_boot::prepared::TransitionIntent,
    ) -> bool {
        self.quarantined(intent)
            && self
                .native_startup
                .iter()
                .chain(self.native_attempts.iter().rev().map(|h| &h.attempt))
                .find(|a| a.intent.as_ref().is_some_and(|i| i.action == intent.action))
                .is_some_and(|prior| {
                    prior.boot_id != intent.boot_id
                        && prior
                            .completed
                            .as_ref()
                            .and_then(|result| result.rejection.as_ref())
                            .is_some_and(|proof| {
                                Some(&proof.payload) == intent.payload.as_ref()
                                    && proof.valid_for(prior)
                            })
                })
    }

    /// A consumed budget is never refunded. Its candidate can only be skipped
    /// when every retained matching attempt proves no effect in this same boot.
    pub(crate) fn backend_rejected(&self, boot: &str, backend: LoadableKernelBackend) -> bool {
        use crate::native_boot::prepared::TransitionAction;
        if !self
            .native_load_budget
            .as_ref()
            .is_some_and(|b| b.boot_id == boot && b.attempted.contains(&backend))
        {
            return false;
        }
        let mut count = 0;
        for attempt in self
            .native_attempts
            .iter()
            .map(|h| &h.attempt)
            .chain(self.native_startup.iter())
            .filter(|a| {
                a.boot_id == boot
                    && a.intent.as_ref().is_some_and(|i| {
                        i.action == TransitionAction::Load(backend) && i.payload.is_some()
                    })
            })
        {
            count += 1;
            if !attempt
                .completed
                .as_ref()
                .and_then(|r| r.rejection.as_ref())
                .is_some_and(|p| p.valid_for(attempt))
            {
                return false;
            }
        }
        count > 0
    }

    pub fn complete_native_startup(&mut self, result: NativeStartupResult) {
        use crate::native_boot::prepared::TransitionAction;
        if let Some(attempt) = &mut self.native_startup {
            if let Some(intent) = &attempt.intent
                && let TransitionAction::Load(backend) = intent.action
                && result
                    .selection
                    .is_some_and(|selected| selected.backend == NativeBackend::from(backend))
            {
                self.native_quarantine.retain(|q| q.backend != backend);
            }
            attempt.completed = Some(result);
        }
    }

    pub fn replace_native_startup(&mut self, attempt: NativeStartup) {
        if let Some(evidence) = attempt
            .intent
            .as_ref()
            .and_then(|intent| intent.selection_evidence.clone())
        {
            self.record_selection_evidence(evidence);
        }
        if attempt
            .intent
            .as_ref()
            .is_some_and(|intent| intent.possible_zygisk_exposure())
        {
            self.note_zygisk_exposure(&attempt.boot_id);
        }
        if let Some(intent) = &attempt.intent
            && let (crate::native_boot::prepared::TransitionAction::Load(backend), Some(payload)) =
                (intent.action, &intent.payload)
        {
            if self
                .native_load_budget
                .as_ref()
                .is_none_or(|budget| budget.boot_id != intent.boot_id)
            {
                self.native_load_budget = Some(NativeLoadBudget {
                    boot_id: intent.boot_id.clone(),
                    attempted: Vec::new(),
                });
            }
            let budget = self.native_load_budget.as_mut().expect("load budget");
            if !budget.attempted.contains(&backend) {
                budget.attempted.push(backend);
            }
            self.native_quarantine.retain(|q| q.backend != backend);
            self.native_quarantine.push(NativeQuarantine {
                backend,
                sha256: payload.sha256.clone(),
            });
        }

        if let Some(previous) = self.native_startup.replace(attempt.clone()) {
            self.native_attempts.push(NativeAttemptHistory {
                attempt: previous,
                superseded_by: attempt.repair_op,
            });
            let overflow = self
                .native_attempts
                .len()
                .saturating_sub(MAX_NATIVE_ATTEMPTS);
            self.native_attempts.drain(..overflow);
        }
    }

    /// All durable resource holds, including startup work without an app receipt.
    pub fn held_resources(&self) -> Vec<ConfigPhase> {
        let mut held: Vec<_> = self
            .expired_holds
            .iter()
            .copied()
            .chain(self.operations.iter().flat_map(JournalEntry::held_phases))
            .collect();
        if self.native_lifecycle_uncertain() || self.bootstrap_uncertain() {
            held.push(ConfigPhase::Native);
        }
        if self.maintenance_guard().blocks_runtime() {
            held.push(ConfigPhase::Maintenance);
        }
        held.sort_by_key(|phase| *phase as u8);
        held.dedup();
        held
    }

    /// Insert or replace one entry, then apply retention.
    pub fn upsert(&mut self, entry: JournalEntry) {
        let op = entry.record.op;
        self.issued_through = self.issued_through.max(op.0);
        if let Some(slot) = self.operations.iter_mut().find(|e| e.record.op == op) {
            *slot = entry;
        } else {
            self.operations.push(entry);
        }
        self.prune();
    }

    /// Drop old settled/superseded receipts and retire their operation identities.
    pub fn prune(&mut self) {
        if self.version >= 22 {
            for entry in &mut self.operations {
                entry.compact_inputs();
            }
        }
        let retain = self.retain_settled;
        let replacement_op = self.replacement.as_ref().map(|w| w.status.operation);
        let offer_op = self
            .backend_offer
            .as_ref()
            .and_then(|offer| offer.operation);
        let projection_op = self.zygisk_projection.as_ref().map(|w| w.operation);
        let bootstrap_resolution_op = self.bootstrap_resolution.as_ref().map(|r| r.operation);
        let withdrawal_op = self.zygisk_withdrawal.as_ref().map(|w| w.operation);
        let followup_op = self
            .withdrawal_followup
            .as_ref()
            .map(|w| w.choice.operation);
        let revocation_op = self
            .zygisk_revocation
            .as_ref()
            .filter(|r| r.uncertain())
            .and_then(|r| r.operation);
        let settled_idxs: Vec<usize> = self
            .operations
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.record.settled.is_some()
                    && Some(e.record.op) != replacement_op
                    && Some(e.record.op) != offer_op
                    && Some(e.record.op) != projection_op
                    && !self
                        .projection_history
                        .iter()
                        .any(|cycle| cycle.retains(e.record.op))
                    && Some(e.record.op) != bootstrap_resolution_op
                    && !self
                        .resolved_bootstraps
                        .iter()
                        .any(|r| r.operation == e.record.op)
                    && Some(e.record.op) != withdrawal_op
                    && Some(e.record.op) != followup_op
                    && Some(e.record.op) != self.debug_restore_op
                    && !(Some(e.record.op) == revocation_op && e.is_revocation_only_repair())
            })
            .map(|(i, _)| i)
            .collect();
        if settled_idxs.len() <= retain {
            return;
        }
        let drop_count = settled_idxs.len() - retain;
        let drop_set: BTreeSet<usize> = settled_idxs.into_iter().take(drop_count).collect();
        let mut kept = Vec::with_capacity(self.operations.len() - drop_count);
        for (i, entry) in self.operations.drain(..).enumerate() {
            if drop_set.contains(&i) {
                let held = entry.held_phases();
                if held.contains(&ConfigPhase::Persist) {
                    self.pending_persist = Some(PendingPersist {
                        admission: entry.admission.clone(),
                        candidate: entry.candidate().cloned(),
                        reset: entry.command == Some(CommandIntent::FullReset),
                    });
                }
                for phase in held {
                    if !self.expired_holds.contains(&phase) {
                        self.expired_holds.push(phase);
                    }
                }
                self.expired_through = self.expired_through.max(entry.record.op.0);
            } else {
                kept.push(entry);
            }
        }
        self.operations = kept;
    }

    /// Restart fencing: any in-flight (`Running`) phase becomes durable `Unknown`.
    /// An accepted but unfinished operation (`settled == None`) is also held as
    /// `Unknown` so remaining `NotAttempted` phases are **not** continued blindly.
    /// Effects are never re-dispatched here; [`crate::recovery`] may resolve Unknown
    /// from durable evidence afterward.
    pub fn fence_unresolved(&mut self) {
        if let Some(work) = self.zygisk_withdrawal.as_mut() {
            work.fence_restart();
            if work.outcome == PhaseOutcome::FailedKnown
                && let Some(entry) = self
                    .operations
                    .iter_mut()
                    .find(|e| e.record.op == work.operation)
                && !entry.finalized_unknown
                && entry.record.settled.is_none()
            {
                entry.record.phases[0].outcome = PhaseOutcome::FailedKnown;
                entry.record.settled = Some(PhaseOutcome::FailedKnown);
            }
        }
        if self
            .bootstrap_resolution
            .as_ref()
            .is_some_and(|resolution| {
                resolution.withdrawal.is_some()
                    && self.zygisk_withdrawal.as_ref().is_some_and(|work| {
                        work.operation == resolution.operation
                            && work.outcome == PhaseOutcome::FailedKnown
                    })
            })
        {
            self.bootstrap_resolution = None;
        }
        if let Some(work) = self.zygisk_bootstrap.as_mut() {
            work.fence_restart();
        }
        if let Some(work) = self.zygisk_projection.as_mut() {
            work.fence_restart();
            // This branch proves the manager was never eligible to spawn. A
            // persisted dispatch intent always stays Unknown instead.
            if work.outcome == PhaseOutcome::FailedKnown
                && let Some(entry) = self
                    .operations
                    .iter_mut()
                    .find(|e| e.record.op == work.operation)
                && !entry.finalized_unknown
                && entry.record.settled.is_none()
            {
                entry.record.phases[0].outcome = PhaseOutcome::FailedKnown;
                entry.record.settled = Some(PhaseOutcome::FailedKnown);
            }
        }
        crate::maintenance::zygisk_projection::history::restore_failed_reentry(self);
        if let Some(work) = self.replacement.as_mut() {
            work.fence_restart();
        }
        if let Some(record) = &self.zygisk_revocation
            && record.state == revocation::RevocationState::Confirmed
            && let Some(operation) = record.operation
            && let Some(entry) = self.get_mut(operation)
            && entry.is_revocation_only_repair()
            && !entry.finalized_unknown
            && entry.record.settled.is_none()
        {
            // The exact subeffect completion is already durable. This does not
            // rewrite a returned/recovered Unknown or infer a policy publication.
            entry.record.phases[0].outcome = PhaseOutcome::Confirmed;
            entry.record.settled = Some(PhaseOutcome::Confirmed);
        }
        if let Some(record) = self.zygisk_revocation.as_mut()
            && record.state == revocation::RevocationState::Running
        {
            record.state = revocation::RevocationState::Unknown;
        }
        if let Some(ledger) = &mut self.kmod_preflights {
            ledger.fence_unresolved();
        }
        for entry in &mut self.operations {
            if entry.record.settled == Some(PhaseOutcome::Unknown) {
                entry.finalized_unknown = true;
            }
            let mut uncertain = entry.record.settled == Some(PhaseOutcome::Unknown)
                || entry.record.settled.is_none();
            for phase in &mut entry.record.phases {
                if phase.outcome == PhaseOutcome::Running {
                    phase.outcome = PhaseOutcome::Unknown;
                    uncertain = true;
                }
            }
            if uncertain {
                entry.record.settled = Some(PhaseOutcome::Unknown);
            }
        }
    }
}

/// Read the journal. Missing means first installation; a present blank/corrupt
/// journal is unavailable, so operation identities are never silently reset.
pub fn read(path: &Path) -> io::Result<Journal> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Journal::default()),
        Err(e) => return Err(e),
    };
    if raw.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "empty operation journal",
        ));
    }
    let journal: Journal = serde_json::from_str(&raw)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("journal parse: {e}")))?;
    if journal.version == 0 || journal.version > JOURNAL_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "journal version {} unsupported (maximum {})",
                journal.version, JOURNAL_VERSION
            ),
        ));
    }
    if journal
        .operations
        .iter()
        .any(|entry| !entry.valid_inputs(journal.version))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid command input for journal schema",
        ));
    }
    if !crate::maintenance::zygisk_projection::history::valid(&journal) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid retired projection history",
        ));
    }
    if journal.resolved_bootstraps.len() > 32
        || journal
            .resolved_bootstraps
            .iter()
            .any(|r| !r.valid_record(&journal))
        || journal
            .resolved_bootstraps
            .windows(2)
            .any(|pair| pair[0].operation.0 >= pair[1].operation.0)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid bootstrap resolution history",
        ));
    }
    if journal
        .bootstrap_resolution
        .as_ref()
        .is_some_and(|r| !r.valid(&journal))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid explicit bootstrap resolution",
        ));
    }
    if journal
        .zygisk_bootstrap
        .as_ref()
        .is_some_and(|work| journal.version < 19 || !work.valid(&journal))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid managed bootstrap record",
        ));
    }
    if !crate::maintenance::zygisk_projection::withdrawal::followup::valid_optional(&journal)
        || !crate::maintenance::zygisk_projection::withdrawal::work::validate_journal(&journal)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid managed withdrawal journal record",
        ));
    }
    if !crate::maintenance::zygisk_projection::work::validate_journal(&journal) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid managed projection journal record",
        ));
    }
    if !crate::server::backend_choice::offer::valid_offer(&journal) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid retained backend migration offer",
        ));
    }
    if !backend_choice::validate_entries(&journal)
        || journal
            .backend_choice
            .as_ref()
            .is_some_and(|r| journal.version < 16 || !r.valid(journal.issued_through))
        || (journal.version < 16
            && journal
                .operations
                .iter()
                .any(|e| matches!(e.command, Some(CommandIntent::StageBackendChoice { .. }))))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid or unsupported backend choice record",
        ));
    }
    if journal
        .native_selection_evidence
        .iter()
        .chain(journal.native_selection_conflict.iter())
        .any(|e| {
            !e.valid()
                || journal.version < 15
                || (e.module_hint.is_some() && !crate::payloads::kmi::corroborates_record(e))
        })
        || journal
            .native_selection_conflict
            .as_ref()
            .is_some_and(|e| !e.conflicting_hints)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid or unsupported retained selection evidence",
        ));
    }
    if journal.version < 15
        && journal
            .native_startup
            .iter()
            .chain(journal.native_attempts.iter().map(|a| &a.attempt))
            .any(|a| {
                a.intent.as_ref().is_some_and(|i| {
                    i.selection_evidence.is_some()
                        || i.bundle
                            .as_ref()
                            .is_some_and(|bundle| bundle.manifest_file_sha256.is_some())
                }) || a.completed.as_ref().is_some_and(|r| {
                    r.status.selection_evidence.is_some() || r.status.selection_conflict.is_some()
                })
            })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "selection evidence is not supported by the recorded journal schema",
        ));
    }
    if let Some(work) = &journal.replacement
        && !crate::maintenance::replacement::valid_journal(&journal, work)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Core replacement identity",
        ));
    }
    if journal.version < 18
        && journal
            .native_startup
            .iter()
            .chain(journal.native_attempts.iter().map(|item| &item.attempt))
            .any(|attempt| {
                attempt
                    .intent
                    .as_ref()
                    .and_then(|i| i.bundle.as_ref())
                    .is_some_and(|b| b.zygisk_recipient.is_some())
            })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "managed recipient requires journal18",
        ));
    }
    // Historical attempts retain their own code evidence after owned retirement;
    // only the current startup needs the live projection work. Neither permits
    // a descriptor operation that this journal never allocated.
    let unallocated_recipient = journal
        .native_startup
        .iter()
        .chain(journal.native_attempts.iter().map(|item| &item.attempt))
        .filter_map(|attempt| {
            attempt
                .intent
                .as_ref()?
                .bundle
                .as_ref()?
                .zygisk_recipient
                .as_ref()
        })
        .any(|recipient| recipient.image.descriptor.operation > journal.issued_through);
    let invalid_managed_recipient = journal
        .native_startup
        .iter()
        .filter_map(|attempt| {
            attempt
                .intent
                .as_ref()?
                .bundle
                .as_ref()?
                .zygisk_recipient
                .as_ref()
        })
        .any(|recipient| !journal.owns_projection_descriptor(&recipient.image.descriptor));
    let invalid_startup = journal
        .native_startup
        .iter()
        .chain(journal.native_attempts.iter().map(|item| &item.attempt))
        .any(|attempt| !attempt.valid());
    if journal
        .zygisk_authority
        .iter()
        .chain(journal.prior_zygisk_authority.iter())
        .any(|a| {
            a.reference().is_none()
                || (journal.version >= 9 && a.operation.0 > journal.issued_through)
        })
        || journal
            .zygisk_revocation
            .as_ref()
            .is_some_and(|r| !r.valid(journal.issued_through))
        || invalid_startup
        || invalid_managed_recipient
        || unallocated_recipient
        || journal.kmod_preflights.as_ref().is_some_and(|l| !l.valid())
        || journal.operations.iter().any(|entry| {
            entry
                .maintenance
                .as_ref()
                .is_some_and(|p| !p.valid() || p.operation != entry.record.op)
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native startup identity",
        ));
    }
    if journal
        .zygisk_exposure_boot
        .as_ref()
        .is_some_and(|boot| boot.is_empty() || boot.len() > 128)
        || journal.zygisk_exposure_boots.len() > MAX_ZYGISK_EXPOSURE_BOOTS
        || journal
            .zygisk_exposure_boots
            .iter()
            .any(|b| b.is_empty() || b.len() > 128)
        || journal.native_attempts.len() > MAX_NATIVE_ATTEMPTS
        || journal.native_quarantine.len() > 4
        || journal
            .native_quarantine
            .iter()
            .any(|q| !valid_sha256(&q.sha256))
        || journal
            .native_load_budget
            .as_ref()
            .is_some_and(|b| b.attempted.len() > 4 || b.boot_id.is_empty() || b.boot_id.len() > 128)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native lifecycle budget exceeded",
        ));
    }
    for entry in &journal.operations {
        if let Some(intent) = &entry.native_intent
            && let Some(authorization) = &intent.zygisk_authorization
        {
            let envelope = vpnhide_protocol::zygisk_activation::Authorization {
                boot_id: authorization.boot_id.clone(),
                generation: authorization.generation,
                wire: intent.wire.clone(),
            };
            if intent.backend != NativeBackend::Zygisk
                || intent.zygisk_module.is_none()
                || authorization.generation != entry.record.op.0
                || envelope.encode().is_none()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid journaled Zygisk authorization",
                ));
            }
        }
    }
    let mut journal = journal;
    if journal.zygisk_authority.is_none() {
        journal.zygisk_authority = journal
            .operations
            .iter()
            .filter(|e| {
                e.record.phases.iter().any(|p| {
                    p.phase == ConfigPhase::Native && p.outcome != PhaseOutcome::NotAttempted
                })
            })
            .filter_map(|e| {
                e.native_intent.clone().map(|intent| ZygiskAuthorityRecord {
                    operation: e.record.op,
                    intent,
                })
            })
            .rfind(|a| a.reference().is_some());
    }
    // Older journals have no independent exposure marker. Preserve the retained
    // startup evidence before pruning; a restart is not a process-generation reset.
    let mut discovered = Vec::new();
    if let Some(boot) = journal.zygisk_exposure_boot.clone() {
        discovered.push(boot);
    }
    for attempt in journal
        .native_attempts
        .iter()
        .map(|i| &i.attempt)
        .chain(journal.native_startup.iter())
    {
        if attempt
            .intent
            .as_ref()
            .is_some_and(|i| i.possible_zygisk_exposure())
            || attempt
                .completed
                .as_ref()
                .and_then(|r| r.selection)
                .is_some_and(|s| s.backend == NativeBackend::Zygisk)
        {
            discovered.push(attempt.boot_id.clone());
        }
    }
    if let Some(a) = journal
        .zygisk_authority
        .as_ref()
        .and_then(|a| a.intent.zygisk_authorization.as_ref())
    {
        discovered.push(a.boot_id.clone());
    }
    if let Some(bootstrap) = &journal.zygisk_bootstrap
        && bootstrap.publication_intent
        && let Some(grant) = &bootstrap.authority.intent.zygisk_authorization
    {
        discovered.push(grant.boot_id.clone());
    }
    for boot in discovered {
        if !journal.zygisk_exposure_boots.contains(&boot) {
            journal.zygisk_exposure_boots.push(boot);
        }
    }
    if journal.zygisk_exposure_boot.is_none() {
        journal.zygisk_exposure_boot = journal.zygisk_exposure_boots.last().cloned();
    }
    let extra = journal
        .zygisk_exposure_boots
        .len()
        .saturating_sub(MAX_ZYGISK_EXPOSURE_BOOTS);
    journal.zygisk_exposure_boots.drain(..extra);
    journal.version = JOURNAL_VERSION;
    journal.retain_settled = journal.retain_settled.min(DEFAULT_RETAIN_SETTLED);
    journal.expired_through = journal
        .retired_ids
        .iter()
        .map(|id| id.0)
        .max()
        .unwrap_or(0)
        .max(journal.expired_through);
    journal.issued_through = journal
        .operations
        .iter()
        .map(|e| e.record.op.0)
        .max()
        .unwrap_or(0)
        .max(journal.issued_through)
        .max(journal.expired_through);
    journal.retired_ids.clear();
    journal.prune();
    Ok(journal)
}

#[cfg(test)]
mod fault_thread_state {
    thread_local! {
        pub(super) static WRITE_FAULT: std::cell::Cell<Option<(usize, bool)>> = const { std::cell::Cell::new(None) };
    }
}
#[cfg(test)]
use fault_thread_state::WRITE_FAULT;

/// Writer-thread-local injection; never enabled in production builds.
#[cfg(test)]
pub(crate) fn fail_write(number: usize, after_rename: bool) {
    WRITE_FAULT.set(Some((number, after_rename)));
}

#[cfg(test)]
fn take_write_fault() -> Option<bool> {
    WRITE_FAULT.with(|fault| match fault.get() {
        Some((1, after)) => {
            fault.set(None);
            Some(after)
        }
        Some((n, after)) => {
            fault.set(Some((n - 1, after)));
            None
        }
        None => None,
    })
}

/// Serialize and write atomically (temp + fsync + rename), mode `0600`.
pub fn write_atomic(path: &Path, journal: &Journal) -> io::Result<()> {
    #[cfg(test)]
    let fault = take_write_fault();
    #[cfg(test)]
    if fault == Some(false) {
        return Err(io::Error::other("injected journal temp write failure"));
    }

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string(journal)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    text.push('\n');

    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&tmp)?;
        f.set_permissions(fs::Permissions::from_mode(0o600))?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    #[cfg(test)]
    if fault == Some(true) {
        // Exercise the same post-rename error wrapper as a failed directory sync.
        return crate::config_file::sync_after_rename(&dir.join("missing-fault-directory"));
    }
    crate::config_file::sync_after_rename(dir)
}

/// Keep the original admission and its recovery evidence intact throughout
/// execution. Only mutate the phase that the admitted operation actually owns.
pub(crate) fn set_phase(
    journal: &mut Journal,
    op: OperationId,
    phase: ConfigPhase,
    outcome: PhaseOutcome,
) -> io::Result<()> {
    let pending = journal
        .get_mut(op)
        .filter(|e| e.record.settled.is_none())
        .and_then(|e| e.record.phases.iter_mut().find(|p| p.phase == phase))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "phase not admitted"))?;
    pending.outcome = outcome;
    Ok(())
}

/// Sync evidence before dispatching an admitted phase.
pub(crate) fn record_phase_running(
    path: &Path,
    journal: &mut Journal,
    op: OperationId,
    running: ConfigPhase,
    native_intent: Option<NativeIntent>,
) -> io::Result<()> {
    set_phase(journal, op, running, PhaseOutcome::Running)?;
    let native_intent = native_intent.or_else(|| {
        journal
            .get(op)
            .and_then(|entry| entry.native_intent.clone())
    });
    if let Some(authorization) = native_intent
        .as_ref()
        .and_then(|i| i.zygisk_authorization.as_ref())
    {
        journal.note_zygisk_exposure(&authorization.boot_id);
        if running == ConfigPhase::Native {
            if let Some(previous) = &journal.zygisk_authority
                && let Some(path) = &previous.intent.zygisk_module
                && let Ok(target) = crate::zygisk::ZygiskTarget::for_revocation(path)
                && let Some(reference) = previous.reference()
                && target.revalidate_identity()
                    == Ok((reference.directory_device, reference.directory_inode))
                && target
                    .read_authorized(&reference.boot_id)
                    .is_ok_and(|actual| {
                        actual.is_some_and(|a| {
                            a.generation == reference.generation && a.wire == previous.intent.wire
                        })
                    })
            {
                journal.prior_zygisk_authority = Some(previous.clone());
            }
            journal.zygisk_authority = Some(ZygiskAuthorityRecord {
                operation: op,
                intent: native_intent.clone().expect("authorization intent"),
            });
        }
    }
    journal.get_mut(op).expect("admitted phase").native_intent = native_intent;
    write_atomic(path, journal)
}

/// Terminal lookup requires only the published result. Retention and
/// compaction run after the last phase, before the result becomes durable.
pub(crate) fn record_settled(
    path: &Path,
    journal: &mut Journal,
    record: OperationRecord,
    config_revision: u64,
) -> io::Result<()> {
    if record.settled.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing settlement",
        ));
    }
    let entry = journal
        .get_mut(record.op)
        .filter(|entry| entry.record.settled.is_none())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "operation not pending"))?;
    entry.finalized_unknown = record.settled == Some(PhaseOutcome::Unknown);
    entry.record = record;
    entry.retain_grant_settings();
    journal.config_revision = config_revision;
    journal.prune();
    write_atomic(path, journal)
}

#[cfg(test)]
pub(crate) fn admit_fixture(
    journal: &mut Journal,
    op: OperationId,
    edit: ConfigEdit,
    candidate: CanonicalConfig,
    plan: &[ConfigPhase],
) {
    journal.upsert(JournalEntry {
        maintenance: None,
        maintenance_report: None,
        admission: None,
        command: None,
        superseded_by: None,
        superseded_phases: vec![],
        finalized_unknown: false,
        base: BaseRef { revision: 0 },
        legacy_edit: Some(edit.into()),
        candidate: Some(candidate.into()),
        native_intent: None,
        record: OperationRecord {
            op,
            phases: plan
                .iter()
                .map(|&phase| PhaseRecord {
                    phase,
                    outcome: PhaseOutcome::NotAttempted,
                })
                .collect(),
            settled: None,
            ports: None,
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_core_rpc::{CanonicalConfig, ConfigToggle};

    #[test]
    fn prior_schemas_keep_operation_counters_and_expired_holds() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.json");
        for version in 1..JOURNAL_VERSION {
            let old = Journal {
                version,
                issued_through: 99,
                expired_through: 80,
                expired_holds: vec![ConfigPhase::Native, ConfigPhase::Ports],
                ..Default::default()
            };
            write_atomic(&path, &old).unwrap();
            let new = read(&path).unwrap();
            assert_eq!(new.version, JOURNAL_VERSION);
            assert_eq!(new.issued_through, 99);
            assert_eq!(new.expired_through, 80);
            assert_eq!(new.expired_holds, old.expired_holds);
        }
    }
    #[test]
    fn startup_schema_upgrade_preserves_hold_and_rejects_corrupt_intent() {
        use crate::native_boot::prepared::{PayloadIdentity, TransitionAction, TransitionIntent};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.json");
        let startup = NativeStartup {
            boot_id: "boot".into(),
            config_revision: 9,
            filesystem_hiding: false,
            intent: None,
            repair_op: None,
            completed: None,
        };
        let mut journal = Journal {
            version: 3,
            native_startup: Some(startup),
            ..Journal::default()
        };
        write_atomic(&path, &journal).unwrap();
        let migrated = read(&path).unwrap();
        assert_eq!(migrated.version, vpnhide_build_contract::JOURNAL_VERSION);
        assert!(migrated.native_startup_uncertain());
        assert_eq!(migrated.native_startup, journal.native_startup);
        journal.version = 4;
        journal.native_startup.as_mut().unwrap().intent = Some(TransitionIntent {
            selection_evidence: None,
            boot_id: "boot".into(),
            filesystem_hiding: false,
            action: TransitionAction::Load(LoadableKernelBackend::Kmod),
            bundle: None,
            payload: Some(PayloadIdentity {
                source: "/fixture/module.ko".into(),
                sha256: "a".repeat(64),
                bytes: 42,
                init_contract: None,
            }),
            retire_zygisk: None,
            retire_directory_identity: None,
        });
        write_atomic(&path, &journal).unwrap();
        assert!(read(&path).unwrap().native_startup_uncertain());
        let original = journal.clone();
        for change in 0..5 {
            journal = original.clone();
            let intent = journal
                .native_startup
                .as_mut()
                .unwrap()
                .intent
                .as_mut()
                .unwrap();
            match change {
                0 => intent.boot_id = "other".into(),
                1 => intent.filesystem_hiding = true,
                2 => intent.payload.as_mut().unwrap().sha256 = "bad".into(),
                3 => intent.payload.as_mut().unwrap().bytes = 0,
                _ => intent.action = TransitionAction::Observe,
            }
            write_atomic(&path, &journal).unwrap();
            let bytes = fs::read(&path).unwrap();
            assert!(read(&path).is_err());
            assert_eq!(
                fs::read(&path).unwrap(),
                bytes,
                "invalid source must be preserved"
            );
        }
        journal = original;
        journal.version = vpnhide_build_contract::JOURNAL_VERSION + 1;
        write_atomic(&path, &journal).unwrap();
        assert!(read(&path).is_err(), "never reset unknown schema");
    }

    #[test]
    fn a_kernel_intent_cannot_introduce_its_own_unaccounted_zygisk_exposure() {
        use crate::native_boot::prepared::{TransitionAction, TransitionIntent};
        let journal = Journal::default();
        for action in [
            TransitionAction::Adopt(NativeBackend::Builtin),
            TransitionAction::Load(LoadableKernelBackend::Kmod),
            TransitionAction::Load(LoadableKernelBackend::Kpm),
        ] {
            let mut intent = TransitionIntent {
                selection_evidence: None,
                boot_id: "boot".into(),
                filesystem_hiding: false,
                action,
                payload: None,
                bundle: None,
                retire_zygisk: None,
                retire_directory_identity: None,
            };
            assert!(journal.check_native_attempt(&intent, false).is_ok());
            intent.retire_zygisk = Some("/verified/legacy-zygisk".into());
            intent.retire_directory_identity = Some((1, 2));
            assert!(journal.check_native_attempt(&intent, false).is_err());
            assert!(journal.check_native_attempt(&intent, true).is_err());
            intent.action = TransitionAction::Observe;
            assert!(
                journal.check_native_attempt(&intent, true).is_ok(),
                "retirement itself remains possible"
            );
        }
        assert!(
            !journal.zygisk_exposed_in("boot"),
            "admission rejection dispatches no effect and invents no history"
        );
    }

    fn edit_debug(on: bool) -> ConfigEdit {
        ConfigEdit::Toggle {
            field: ConfigToggle::Debug,
            enabled: on,
        }
    }

    fn confirmed(op: u64) -> JournalEntry {
        JournalEntry {
            maintenance: None,
            maintenance_report: None,
            admission: None,
            command: None,
            superseded_by: None,
            superseded_phases: Vec::new(),
            finalized_unknown: false,
            native_intent: None,
            base: BaseRef { revision: 0 },
            legacy_edit: Some(edit_debug(true).into()),
            candidate: Some(
                CanonicalConfig {
                    debug: true,
                    ..Default::default()
                }
                .into(),
            ),
            record: OperationRecord {
                op: OperationId(op),
                phases: vec![PhaseRecord {
                    phase: ConfigPhase::Persist,
                    outcome: PhaseOutcome::Confirmed,
                }],
                settled: Some(PhaseOutcome::Confirmed),
                ports: None,
            },
        }
    }

    #[test]
    fn authority_migration_uses_execution_order_instead_of_reserved_id_order() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.json");
        let mut journal = Journal::default();
        for id in [8, 7] {
            let intent = NativeIntent {
                backend: NativeBackend::Zygisk,
                wire: "vpnhide 2 config\ndebug 0\ndefault 0\nend 0\n".into(),
                zygisk_module: Some(root.path().join("module")),
                zygisk_authorization: Some(ZygiskAuthorizationIntent {
                    boot_id: "12345678-1234-1234-1234-123456789abc".into(),
                    generation: id,
                    directory_identity: (1, 2),
                }),
            };
            admit_fixture(
                &mut journal,
                OperationId(id),
                edit_debug(true),
                CanonicalConfig::default(),
                &[ConfigPhase::Native],
            );
            record_phase_running(
                &path,
                &mut journal,
                OperationId(id),
                ConfigPhase::Native,
                Some(intent),
            )
            .unwrap();
            record_settled(
                &path,
                &mut journal,
                OperationRecord {
                    op: OperationId(id),
                    phases: vec![PhaseRecord {
                        phase: ConfigPhase::Native,
                        outcome: PhaseOutcome::Confirmed,
                    }],
                    settled: Some(PhaseOutcome::Confirmed),
                    ports: None,
                },
                0,
            )
            .unwrap();
        }
        let mut old = serde_json::to_value(&journal).unwrap();
        old["version"] = 8.into();
        old.as_object_mut().unwrap().remove("zygisk_authority");
        fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(
            read(&path).unwrap().zygisk_authority.unwrap().operation,
            OperationId(7)
        );
    }

    #[test]
    fn authority_survives_receipt_pruning_and_migrates_schema_eight_without_losing_exposure() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.json");
        let intent = NativeIntent {
            backend: NativeBackend::Zygisk,
            wire: "vpnhide 2 config\ndebug 0\ndefault 0\nend 0\n".into(),
            zygisk_module: Some(root.path().join("module")),
            zygisk_authorization: Some(ZygiskAuthorizationIntent {
                boot_id: "12345678-1234-1234-1234-123456789abc".into(),
                generation: 7,
                directory_identity: (1, 2),
            }),
        };
        let mut journal = Journal::default();
        admit_fixture(
            &mut journal,
            OperationId(7),
            edit_debug(true),
            CanonicalConfig::default(),
            &[ConfigPhase::Native],
        );
        record_phase_running(
            &path,
            &mut journal,
            OperationId(7),
            ConfigPhase::Native,
            Some(intent.clone()),
        )
        .unwrap();
        let authority = journal.zygisk_authority.clone().unwrap();
        assert!(authority.reference().is_some());
        assert_eq!(
            read(&path).unwrap().zygisk_authority,
            Some(authority.clone())
        );
        let mut old = serde_json::to_value(&journal).unwrap();
        old["version"] = 8.into();
        old.as_object_mut().unwrap().remove("zygisk_authority");
        fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let upgraded = read(&path).unwrap();
        assert_eq!(upgraded.zygisk_authority, Some(authority.clone()));
        assert_eq!(upgraded.zygisk_exposure_boot, journal.zygisk_exposure_boot);
        journal.retain_settled = 0;
        record_settled(
            &path,
            &mut journal,
            OperationRecord {
                op: OperationId(7),
                phases: vec![PhaseRecord {
                    phase: ConfigPhase::Native,
                    outcome: PhaseOutcome::Confirmed,
                }],
                settled: Some(PhaseOutcome::Confirmed),
                ports: None,
            },
            0,
        )
        .unwrap();
        journal.prune();
        assert!(journal.operations.is_empty());
        write_atomic(&path, &journal).unwrap();
        assert_eq!(read(&path).unwrap().zygisk_authority, Some(authority));
        assert!(read(&path).unwrap().zygisk_exposure_boot.is_some());
        journal.zygisk_authority.as_mut().unwrap().operation = OperationId(8);
        journal
            .zygisk_authority
            .as_mut()
            .unwrap()
            .intent
            .zygisk_authorization
            .as_mut()
            .unwrap()
            .generation = 8;
        assert!(
            journal
                .zygisk_authority
                .as_ref()
                .unwrap()
                .reference()
                .is_some()
        );
        write_atomic(&path, &journal).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(read(&path).is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn authorization_generation_must_belong_to_its_durable_operation() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.json");
        let mut journal = Journal::default();
        let mut entry = confirmed(7);
        entry.native_intent = Some(NativeIntent {
            backend: NativeBackend::Zygisk,
            wire: "vpnhide 2 config\ndebug 0\ndefault 0\nend 0\n".into(),
            zygisk_module: Some(root.path().join("module")),
            zygisk_authorization: Some(ZygiskAuthorizationIntent {
                boot_id: "12345678-1234-1234-1234-123456789abc".into(),
                generation: 7,
                directory_identity: (1, 2),
            }),
        });
        journal.upsert(entry);
        write_atomic(&path, &journal).unwrap();
        assert_eq!(
            read(&path).unwrap().version,
            vpnhide_build_contract::JOURNAL_VERSION
        );
        journal
            .get_mut(OperationId(7))
            .unwrap()
            .native_intent
            .as_mut()
            .unwrap()
            .zygisk_authorization
            .as_mut()
            .unwrap()
            .generation = 6;
        write_atomic(&path, &journal).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(read(&path).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn old_completed_imports_shrink_but_requests_and_resulting_settings_still_compare() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("operations.json");
        let mut requested = CanonicalConfig::default();
        for index in 0..100 {
            requested.apps.insert(
                format!("org.example.app{index}"),
                vpnhide_core_rpc::AppConfig {
                    java: true,
                    ..Default::default()
                },
            );
        }
        let edit = ConfigEdit::Replace {
            config: requested.clone(),
        };
        // A logging lease can change the candidate without changing the caller's payload.
        let mut actual = requested.clone();
        actual.debug = true;
        let mut old = Journal {
            version: 21,
            ..Default::default()
        };
        for id in 1..=8 {
            let mut entry = confirmed(id);
            entry.command = Some(CommandIntent::Import {
                cleanup_legacy: false,
            });
            entry.legacy_edit = Some(edit.clone().into());
            entry.candidate = Some(actual.clone().into());
            old.upsert(entry);
        }
        let input = serde_json::to_vec(&old).unwrap();
        assert!(String::from_utf8_lossy(&input).contains("org.example.app99"));
        fs::write(&path, &input).unwrap();
        let upgraded = read(&path).unwrap();
        assert_eq!(upgraded.version, JOURNAL_VERSION);
        assert_eq!(upgraded.operations.len(), 8);
        write_atomic(&path, &upgraded).unwrap();
        let output = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&output).contains("org.example.app99"));
        assert!(output.len() < input.len() / 10);
        let reloaded = read(&path).unwrap();
        assert_eq!(upgraded, reloaded);
        for id in 1..=8 {
            let entry = reloaded.get(OperationId(id)).unwrap();
            assert!(entry.legacy_edit.as_ref().unwrap().matches(&edit));
            assert!(
                !entry
                    .legacy_edit
                    .as_ref()
                    .unwrap()
                    .matches(&ConfigEdit::Replace {
                        config: actual.clone()
                    })
            );
            assert_eq!(entry.candidate(), None);
            assert!(entry.matches_candidate(Some(&actual)));
            assert!(!entry.matches_candidate(Some(&requested)));
            assert!(!entry.matches_candidate(None));
            assert_eq!(entry.record, old.get(OperationId(id)).unwrap().record);
        }
    }

    #[test]
    fn pending_command_copies_share_inputs_but_settle_independently() {
        let mut entry = confirmed(1);
        entry.record.settled = None;
        entry.record.phases[0].outcome = PhaseOutcome::Running;
        entry.legacy_edit = Some(
            ConfigEdit::Replace {
                config: entry.candidate().unwrap().clone(),
            }
            .into(),
        );
        let mut pending = Journal::default();
        pending.upsert(entry);
        let mut next = pending.clone();
        let original = &pending.operations[0];
        let copy = &next.operations[0];
        assert!(std::ptr::eq(
            original.legacy_edit.as_ref().unwrap().exact().unwrap(),
            copy.legacy_edit.as_ref().unwrap().exact().unwrap()
        ));
        assert!(std::ptr::eq(
            original.candidate().unwrap(),
            copy.candidate().unwrap()
        ));
        set_phase(
            &mut next,
            OperationId(1),
            ConfigPhase::Persist,
            PhaseOutcome::Confirmed,
        )
        .unwrap();
        let done = &mut next.operations[0];
        done.record.settled = Some(PhaseOutcome::Confirmed);
        done.compact_inputs();
        assert!(done.candidate().is_none());
        assert!(done.legacy_edit.as_ref().unwrap().exact().is_none());
        assert_eq!(original.record.phases[0].outcome, PhaseOutcome::Running);
        assert!(original.candidate().is_some());
        assert!(original.legacy_edit.as_ref().unwrap().exact().is_some());
    }

    #[test]
    fn legacy_and_current_recovery_evidence_cannot_be_mixed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("operations.json");
        let mut old = Journal {
            version: 22,
            ..Default::default()
        };
        let mut entry = confirmed(1);
        entry.command = Some(CommandIntent::Edit);
        entry.legacy_edit = Some(ConfigEdit::RepairActivation.into());
        old.upsert(entry);
        let mut raw = serde_json::to_value(old).unwrap();
        let read_raw = |value: &serde_json::Value| {
            fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
            read(&path)
        };
        assert!(read_raw(&raw).unwrap().operations[0].is_activation_recovery());
        raw["operations"][0]["command"] = "RecoverActivation".into();
        assert!(read_raw(&raw).is_err());
        raw["version"] = JOURNAL_VERSION.into();
        assert!(read_raw(&raw).is_err());
        raw["operations"][0].as_object_mut().unwrap().remove("edit");
        assert!(read_raw(&raw).unwrap().operations[0].is_activation_recovery());
        raw["version"] = 22.into();
        assert!(read_raw(&raw).is_err());
        raw["version"] = JOURNAL_VERSION.into();
        raw["operations"][0]["command"] = "AuthorizeNative".into();
        assert!(!read_raw(&raw).unwrap().operations[0].is_activation_recovery());
        raw["operations"][0]["command"] = "Edit".into();
        assert!(read_raw(&raw).is_err());
    }

    #[test]
    fn compact_evidence_cannot_be_substituted_for_pending_input_or_an_authorization() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("operations.json");
        let mut j = Journal::default();
        j.upsert(confirmed(1));
        assert!(matches!(
            j.operations[0].candidate,
            Some(ReceiptValue::Fingerprint(_))
        ));
        for variant in 0..6 {
            let mut invalid = j.clone();
            let entry = &mut invalid.operations[0];
            match variant {
                0 => invalid.version = 21,
                1 => entry.record.settled = None,
                2 => entry.record.settled = Some(PhaseOutcome::Unknown),
                3 => entry.record.phases[0].outcome = PhaseOutcome::Running,
                4 => entry.record.phases[0].outcome = PhaseOutcome::Unknown,
                _ => {
                    entry.native_intent = Some(NativeIntent {
                        backend: NativeBackend::Zygisk,
                        wire: String::new(),
                        zygisk_module: None,
                        zygisk_authorization: None,
                    })
                }
            }
            write_atomic(&path, &invalid).unwrap();
            assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        assert!(
            set_phase(
                &mut j,
                OperationId(1),
                ConfigPhase::Persist,
                PhaseOutcome::Running
            )
            .is_err()
        );
    }

    #[test]
    fn settled_repair_without_a_native_wire_does_not_become_a_revocation() {
        let mut j = Journal::default();
        let mut e = confirmed(1);
        e.command = Some(CommandIntent::Edit);
        e.legacy_edit = Some(ConfigEdit::RepairActivation.into());
        e.record.phases[0].phase = ConfigPhase::Native;
        e.admission = Some(Admission {
            from_revision: 3,
            commit_revision: 3,
            writes: vec![],
        });
        j.upsert(e);
        assert!(!j.operations[0].is_revocation_only_repair());
        j.operations[0].candidate = None;
        assert!(j.operations[0].is_revocation_only_repair());
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        let mut j = Journal {
            config_revision: 3,
            ..Journal::default()
        };
        j.upsert(confirmed(1));
        write_atomic(&path, &j).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(read(&path).unwrap(), j);
    }

    #[test]
    fn present_blank_journal_cannot_reset_issued_identities() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        fs::write(&path, "\n").unwrap();
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn fence_turns_running_into_unknown_without_inventing_success() {
        let mut j = Journal::default();
        j.upsert(JournalEntry {
            maintenance: None,
            maintenance_report: None,
            admission: None,
            command: None,
            superseded_by: None,
            superseded_phases: Vec::new(),
            finalized_unknown: false,
            native_intent: None,
            base: BaseRef { revision: 1 },
            legacy_edit: Some(edit_debug(true).into()),
            candidate: Some(
                CanonicalConfig {
                    debug: true,
                    ..Default::default()
                }
                .into(),
            ),
            record: OperationRecord {
                op: OperationId(7),
                phases: vec![
                    PhaseRecord {
                        phase: ConfigPhase::Persist,
                        outcome: PhaseOutcome::Confirmed,
                    },
                    PhaseRecord {
                        phase: ConfigPhase::Native,
                        outcome: PhaseOutcome::Running,
                    },
                ],
                settled: None,
                ports: None,
            },
        });
        j.fence_unresolved();
        let e = j.get(OperationId(7)).unwrap();
        assert_eq!(e.record.phases[1].outcome, PhaseOutcome::Unknown);
        assert_eq!(e.record.settled, Some(PhaseOutcome::Unknown));
        assert_eq!(
            e.legacy_edit.as_ref().unwrap().exact(),
            Some(&edit_debug(true))
        );
    }

    #[test]
    fn retention_retires_ids_so_retry_cannot_mutate() {
        let mut j = Journal {
            retain_settled: 2,
            ..Journal::default()
        };
        j.upsert(confirmed(1));
        j.upsert(confirmed(2));
        j.upsert(confirmed(3));
        assert!(j.get(OperationId(1)).is_none());
        assert!(j.is_retired(OperationId(1)));
        assert!(j.get(OperationId(2)).is_some());
        assert!(j.get(OperationId(3)).is_some());
        // Unknown receipts may expire; resource uncertainty outlives the receipt.
        j.upsert(JournalEntry {
            maintenance: None,
            maintenance_report: None,
            admission: None,
            command: None,
            superseded_by: None,
            superseded_phases: Vec::new(),
            finalized_unknown: false,
            native_intent: None,
            base: BaseRef { revision: 0 },
            legacy_edit: Some(
                ConfigEdit::Replace {
                    config: CanonicalConfig::default(),
                }
                .into(),
            ),
            candidate: Some(CanonicalConfig::default().into()),
            record: OperationRecord {
                op: OperationId(99),
                phases: vec![PhaseRecord {
                    phase: ConfigPhase::Native,
                    outcome: PhaseOutcome::Unknown,
                }],
                settled: Some(PhaseOutcome::Unknown),
                ports: None,
            },
        });
        j.upsert(confirmed(4));
        j.upsert(confirmed(5));
        assert!(j.get(OperationId(99)).is_none());
        assert!(j.expired_holds.contains(&ConfigPhase::Native));
        assert!(j.has_unknown());
        assert!(j.is_retired(OperationId(2)) || j.get(OperationId(2)).is_none());
    }

    #[test]
    fn crash_window_intent_survives_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        let mut j = Journal::default();
        let candidate = CanonicalConfig {
            debug: true,
            ..Default::default()
        };
        admit_fixture(
            &mut j,
            OperationId(1),
            edit_debug(true),
            candidate.clone(),
            &[ConfigPhase::Persist, ConfigPhase::Native],
        );
        record_phase_running(&path, &mut j, OperationId(1), ConfigPhase::Persist, None).unwrap();
        // Simulate kill before Persist completes: reload + fence.
        let mut reloaded = read(&path).unwrap();
        reloaded.fence_unresolved();
        let e = reloaded.get(OperationId(1)).unwrap();
        assert_eq!(e.record.settled, Some(PhaseOutcome::Unknown));
        assert_eq!(
            e.legacy_edit.as_ref().unwrap().exact(),
            Some(&edit_debug(true))
        );
        assert!(
            e.record
                .phases
                .iter()
                .any(|p| p.phase == ConfigPhase::Persist && p.outcome == PhaseOutcome::Unknown)
        );
    }

    #[test]
    fn native_exact_intent_survives_later_phases_and_settle() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("operations.json");
        let mut journal = Journal::default();
        let mut candidate = CanonicalConfig::default();
        candidate
            .apps
            .entry("com.example.java".into())
            .or_default()
            .java = true;
        candidate
            .apps
            .entry("com.example.game".into())
            .or_default()
            .native
            .enabled = true;
        let edit = ConfigEdit::RepairActivation;
        let intent = NativeIntent {
            zygisk_authorization: None,
            backend: NativeBackend::Zygisk,
            wire: "vpnhide 2 config\ndebug 0\ntargets f 278b\nend 1\n".into(),
            zygisk_module: Some(dir.path().join("zygisk")),
        };
        let plan = [ConfigPhase::Native, ConfigPhase::Ports];
        admit_fixture(&mut journal, OperationId(1), edit, candidate.clone(), &plan);
        record_phase_running(
            &path,
            &mut journal,
            OperationId(1),
            ConfigPhase::Native,
            Some(intent.clone()),
        )
        .unwrap();
        set_phase(
            &mut journal,
            OperationId(1),
            ConfigPhase::Native,
            PhaseOutcome::Confirmed,
        )
        .unwrap();
        record_phase_running(
            &path,
            &mut journal,
            OperationId(1),
            ConfigPhase::Ports,
            None,
        )
        .unwrap();
        assert_eq!(
            read(&path)
                .unwrap()
                .get(OperationId(1))
                .unwrap()
                .candidate(),
            Some(&candidate)
        );
        let mut record = journal.get(OperationId(1)).unwrap().record.clone();
        record.phases[1].outcome = PhaseOutcome::Confirmed;
        record.settled = Some(PhaseOutcome::Confirmed);
        record_settled(&path, &mut journal, record, 0).unwrap();
        let recovered = read(&path).unwrap();
        let entry = recovered.get(OperationId(1)).unwrap();
        assert_eq!(entry.native_intent, Some(intent));
        assert!(entry.matches_candidate(Some(&candidate)));
        candidate.apps.remove("com.example.java");
        assert_eq!(entry.candidate(), Some(&candidate));
        candidate.apps.clear();
        assert!(!entry.matches_candidate(Some(&candidate)));
    }
}
