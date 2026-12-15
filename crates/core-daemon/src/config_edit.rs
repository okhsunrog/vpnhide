//! Core and the APK preview share one pure reducer/admission contract.
//! Durable state, writer serialization and effects remain in the daemon.
pub use vpnhide_core_rpc::config_edit::*;

use vpnhide_core_rpc::{BaseRef, MAX_BATCH_EDITS, SubmitError};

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

    /// A command with no settings intent can use an older revision even
    /// after compaction. Future bases are always rejected.
    pub fn check_paths(
        &self,
        base: BaseRef,
        current: u64,
        writes: Option<&[FieldPath]>,
    ) -> Result<(), SubmitError> {
        if base.revision < self.floor && writes.is_some() {
            return Err(SubmitError::Conflict {
                field: "config".into(),
            });
        }
        match conflict_path(
            base.revision,
            current,
            writes.unwrap_or_default(),
            &self.fields,
        ) {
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
    use vpnhide_core_rpc::{ConfigEdit, ConfigToggle};

    #[test]
    fn compaction_refuses_old_editors_but_current_edits_and_repairs_still_work() {
        let mut guard = EditGuard::new(7);
        guard.record(&["debug".into()], 8);
        let edit = ConfigEdit::Toggle {
            field: ConfigToggle::Debug,
            enabled: true,
        };
        let writes = write_set(&edit);
        let stale = BaseRef { revision: 7 };
        assert_eq!(
            guard.check_paths(stale, 8, Some(&writes)),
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
            guard.check_paths(stale, 9, Some(&writes)),
            Err(SubmitError::Conflict {
                field: "config".into()
            })
        );
        assert!(
            guard
                .check_paths(BaseRef { revision: 9 }, 9, Some(&writes))
                .is_ok()
        );
        assert!(guard.check_paths(stale, 9, None).is_ok());
        assert!(
            guard
                .check_paths(BaseRef { revision: 10 }, 9, None)
                .is_err()
        );
    }
}
