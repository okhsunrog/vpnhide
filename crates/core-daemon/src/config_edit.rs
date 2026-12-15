//! Core and the APK preview share one pure reducer/admission contract.
//! Durable state, writer serialization and effects remain in the daemon.
pub use vpnhide_core_rpc::config_edit::*;

use vpnhide_core_rpc::{BaseRef, ConfigEdit, MAX_BATCH_EDITS, SubmitError};

/// Only editors in this worker epoch can merge. Once the bounded field index
/// fills, older editors must refresh rather than overwriting a forgotten change.
#[derive(Clone, Default)]
pub(crate) struct EditGuard {
    floor: u64,
    fields: std::collections::BTreeMap<FieldPath, u64>,
}

impl EditGuard {
    pub fn new(revision: u64) -> Self {
        Self {
            floor: revision,
            ..Self::default()
        }
    }

    pub fn check(&self, base: BaseRef, current: u64, edit: &ConfigEdit) -> Result<(), SubmitError> {
        if base.revision < self.floor && !matches!(edit, ConfigEdit::RepairActivation) {
            return Err(SubmitError::Conflict {
                field: "config".into(),
            });
        }
        match conflict_field(base.revision, current, edit, &self.fields) {
            Some(field) => Err(SubmitError::Conflict { field }),
            None => Ok(()),
        }
    }

    pub fn record(&mut self, writes: &[FieldPath], revision: u64) {
        if revision <= self.floor {
            return;
        }
        note_writes(&mut self.fields, writes, revision);
        if self.fields.len() > MAX_BATCH_EDITS {
            self.floor = revision;
            self.fields.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_core_rpc::ConfigToggle;

    #[test]
    fn compaction_refuses_old_editors_but_current_edits_and_repairs_still_work() {
        let mut guard = EditGuard::new(7);
        guard.record(&["debug".into()], 8);
        let edit = ConfigEdit::Toggle {
            field: ConfigToggle::Debug,
            enabled: true,
        };
        let stale = BaseRef { revision: 7 };
        assert_eq!(
            guard.check(stale, 8, &edit),
            Err(SubmitError::Conflict {
                field: "debug".into()
            })
        );
        let many: Vec<_> = (0..MAX_BATCH_EDITS)
            .map(|n| format!("apps/org.example.p{n}/java"))
            .collect();
        guard.record(&many, 9);
        assert!(guard.fields.is_empty());
        assert_eq!(
            guard.check(stale, 9, &edit),
            Err(SubmitError::Conflict {
                field: "config".into()
            })
        );
        assert!(guard.check(BaseRef { revision: 9 }, 9, &edit).is_ok());
        assert!(guard.check(stale, 9, &ConfigEdit::RepairActivation).is_ok());
        assert!(
            guard
                .check(BaseRef { revision: 10 }, 9, &ConfigEdit::RepairActivation)
                .is_err()
        );
    }
}
