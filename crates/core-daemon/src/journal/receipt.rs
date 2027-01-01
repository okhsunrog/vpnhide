//! A finished request can still be deduplicated without retaining its input.
//! Only ordered, secret-free ConfigEdit and CanonicalConfig values use this
//! representation. Full values preserve the pre-22 JSON shape.
use super::{CanonicalConfig, ConfigEdit, JournalEntry, NativeBackend, PhaseOutcome};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io, sync::Arc};

// Stream the same JSON bytes as before without allocating a second copy of the config.
#[derive(Default)]
struct ReceiptHash(Sha256);

impl io::Write for ReceiptHash {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReceiptValue<T> {
    /// SHA-256 of the typed JSON, with deterministic map and set ordering.
    Fingerprint([u8; 32]),
    /// Only the record's progress changes while the writer prepares and
    /// publishes a transition. All working copies share this immutable input.
    Exact(Arc<T>),
}

impl<T> From<T> for ReceiptValue<T> {
    fn from(value: T) -> Self {
        Self::Exact(Arc::new(value))
    }
}

impl<T: Serialize + Eq> ReceiptValue<T> {
    pub(crate) fn fingerprint(value: &T) -> [u8; 32] {
        let mut hash = ReceiptHash::default();
        serde_json::to_writer(&mut hash, value).expect("typed receipt value serializes");
        hash.0.finalize().into()
    }

    fn compact(&mut self) {
        if let Self::Exact(value) = self {
            *self = Self::Fingerprint(Self::fingerprint(value));
        }
    }

    pub(crate) fn matches(&self, value: &T) -> bool {
        match self {
            Self::Fingerprint(hash) => *hash == Self::fingerprint(value),
            Self::Exact(original) => **original == *value,
        }
    }

    pub(crate) fn exact(&self) -> Option<&T> {
        match self {
            Self::Exact(value) => Some(value),
            Self::Fingerprint(_) => None,
        }
    }
}

/// Keep package identity, including unavailable packages. UID resolution is
/// redone on boot. Kernel overrides and Java or Ports roles do not affect Zygisk.
fn zygisk_settings(config: &CanonicalConfig) -> CanonicalConfig {
    let mut scoped = CanonicalConfig {
        version: config.version,
        debug: config.debug,
        ..Default::default()
    };
    let feature = crate::config_edit::FILESYSTEM_FEATURE;
    if config.settings.optional_features.contains(feature) {
        scoped.settings.optional_features.insert(feature.into());
    }
    for (pkg, app) in &config.apps {
        if app.native.enabled {
            let role = &mut scoped.apps.entry(pkg.clone()).or_default().native;
            role.enabled = true;
            role.zygisk.clone_from(&app.native.zygisk);
        }
    }
    scoped
}

impl JournalEntry {
    fn confirmed_zygisk(&self) -> bool {
        self.native_intent
            .as_ref()
            .is_some_and(|i| i.backend == NativeBackend::Zygisk)
            && self.record.settled == Some(PhaseOutcome::Confirmed)
            && !self.finalized_unknown
            && !self.superseded_phases.contains(&super::ConfigPhase::Native)
            && self.record.phases.iter().any(|p| {
                p.phase == super::ConfigPhase::Native && p.outcome == PhaseOutcome::Confirmed
            })
            && !self
                .record
                .phases
                .iter()
                .any(|p| matches!(p.outcome, PhaseOutcome::Running | PhaseOutcome::Unknown))
    }

    /// Only after the last possible Persist readback. Interrupted commands
    /// still need the complete file.
    pub(super) fn retain_grant_settings(&mut self) {
        if self.confirmed_zygisk()
            && let Some(config) = self.candidate()
        {
            self.candidate = Some(zygisk_settings(config).into());
        }
    }

    pub(crate) fn confirms_grant(&self, authority: &super::ZygiskAuthorityRecord) -> bool {
        self.record.op == authority.operation
            && self.native_intent.as_ref() == Some(&authority.intent)
            && self.confirmed_zygisk()
    }

    pub(crate) fn matches_grant(
        &self,
        authority: &super::ZygiskAuthorityRecord,
        config: &CanonicalConfig,
    ) -> bool {
        self.confirms_grant(authority) && self.matches_candidate(Some(config))
    }

    pub(crate) fn candidate(&self) -> Option<&CanonicalConfig> {
        self.candidate.as_ref()?.exact()
    }

    pub(crate) fn matches_candidate(&self, config: Option<&CanonicalConfig>) -> bool {
        match (&self.candidate, config) {
            (Some(ReceiptValue::Exact(old)), Some(value)) if self.confirmed_zygisk() => {
                zygisk_settings(old) == zygisk_settings(value)
            }
            (Some(proof), Some(value)) => proof.matches(value),
            (None, None) => true,
            _ => false,
        }
    }

    fn can_compact(&self) -> bool {
        matches!(self.record.settled, Some(PhaseOutcome::Confirmed | PhaseOutcome::FailedKnown))
            && !self.finalized_unknown
            && !self.record.phases.iter().any(|p| matches!(p.outcome, PhaseOutcome::Running | PhaseOutcome::Unknown))
            // The installer needs the original command and Zygisk roles
            // for a prior or current Zygisk grant, including legacy handoff.
            && self.native_intent.as_ref().is_none_or(|i| i.backend != NativeBackend::Zygisk)
    }

    pub(crate) fn valid_marker(&self) -> bool {
        self.legacy_edit
            .as_ref()
            .is_none_or(|old| old.exact() == Some(&ConfigEdit::RepairActivation))
    }

    pub(crate) fn is_activation_recovery(&self) -> bool {
        use super::CommandIntent::*;
        match (&self.command, &self.legacy_edit) {
            (Some(RecoverActivation), None) => true,
            (Some(Edit), Some(old)) => old.exact() == Some(&ConfigEdit::RepairActivation),
            _ => false,
        }
    }

    /// The schema-22 request fingerprint covered the tagged Replace value.
    /// Only a retry against an older receipt needs that representation.
    pub(crate) fn matches_request(
        &self,
        intent: &super::CommandIntent,
        import: Option<&CanonicalConfig>,
    ) -> bool {
        use super::CommandIntent::*;
        let Some(old) = &self.legacy_edit else {
            return self.command.as_ref() == Some(intent);
        };
        match (&self.command, intent) {
            (Some(Edit) | None, RecoverActivation) | (Some(CleanupLegacy), CleanupLegacy) => {
                old.exact() == Some(&ConfigEdit::RepairActivation)
            }
            (
                Some(Import {
                    cleanup_legacy: previous,
                }),
                ImportSettings { cleanup_legacy, .. },
            ) => {
                previous == cleanup_legacy
                    && import.is_some_and(|config| {
                        old.matches(&ConfigEdit::Replace {
                            config: config.clone(),
                        })
                    })
            }
            (Some(ClearSuperkey), ClearSuperkey) => {
                old.exact()
                    == Some(&ConfigEdit::Toggle {
                        field: vpnhide_core_rpc::ConfigToggle::RememberSuperkey,
                        enabled: false,
                    })
            }
            _ => false,
        }
    }

    pub(crate) fn valid_inputs(&self, version: u32) -> bool {
        use super::CommandIntent::*;
        match (&self.command, &self.legacy_edit) {
            (None | Some(Edit | Import { .. }), None) => return false,
            (
                Some(RecoverActivation | AuthorizeNative | Capture { .. } | ImportSettings { .. }),
                Some(_),
            ) => return false,
            (_, None) if version < 23 => return false,
            _ => {}
        }
        let compact = self
            .legacy_edit
            .as_ref()
            .is_some_and(|v| v.exact().is_none())
            || matches!(self.candidate, Some(ReceiptValue::Fingerprint(_)));
        !compact || (version >= 22 && self.can_compact())
    }

    pub(super) fn compact_inputs(&mut self) {
        if !self.can_compact() {
            return;
        }
        if let Some(old) = &mut self.legacy_edit
            && matches!(
                old.exact(),
                Some(ConfigEdit::Replace { .. } | ConfigEdit::Batch { .. })
            )
        {
            old.compact();
        }
        if let Some(candidate) = &mut self.candidate {
            candidate.compact();
        }
    }
}
