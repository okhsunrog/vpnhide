//! A finished request can still be deduplicated without retaining its input.
//! Only ordered, secret-free ConfigEdit and CanonicalConfig values use this
//! representation. Full values preserve the pre-22 JSON shape.
use super::{CanonicalConfig, ConfigEdit, JournalEntry, NativeBackend, PhaseOutcome};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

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
        let mut hash = Sha256::new();
        serde_json::to_writer(&mut hash, value).expect("typed receipt value serializes");
        hash.finalize().into()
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

impl JournalEntry {
    pub(crate) fn candidate(&self) -> Option<&CanonicalConfig> {
        self.candidate.as_ref()?.exact()
    }

    pub(crate) fn matches_candidate(&self, config: Option<&CanonicalConfig>) -> bool {
        match (&self.candidate, config) {
            (Some(proof), Some(value)) => proof.matches(value),
            (None, None) => true,
            _ => false,
        }
    }

    fn can_compact(&self) -> bool {
        matches!(self.record.settled, Some(PhaseOutcome::Confirmed | PhaseOutcome::FailedKnown))
            && !self.finalized_unknown
            && !self.record.phases.iter().any(|p| matches!(p.outcome, PhaseOutcome::Running | PhaseOutcome::Unknown))
            // The installer can need the original command and complete roles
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
