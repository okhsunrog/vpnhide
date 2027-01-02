//! One native read projection for UI, agent and export. No device I/O, loading,
//! inventory resolution or inference from the hooks which happened to install.
use vpnhide_core_rpc::*;

use crate::journal::{Journal, NativeStartup};
use crate::native_boot::prepared::TransitionAction;

pub(crate) fn publish_selection_evidence(boot: &mut NativeBootStatus, journal: &Journal) {
    boot.selection_evidence = journal
        .native_selection_evidence
        .clone()
        .filter(|e| e.boot_id == boot.boot_id)
        .or(boot.selection_evidence.take());
    boot.selection_conflict = journal
        .native_selection_conflict
        .clone()
        .filter(|e| e.boot_id == boot.boot_id);
}

fn implementation(attempt: &NativeStartup) -> Option<NativeImplementation> {
    let intent = attempt.intent.as_ref()?;
    let backend = intent.action.backend()?;
    let source = if backend == NativeBackend::Builtin {
        NativeImplementationSource::Builtin
    } else if intent.bundle.is_some() {
        NativeImplementationSource::Bundled
    } else if intent.payload.is_some() || matches!(intent.action, TransitionAction::Adopt(_)) {
        NativeImplementationSource::Legacy
    } else {
        NativeImplementationSource::Unknown
    };
    Some(NativeImplementation {
        backend,
        source,
        manifest_sha256: intent
            .bundle
            .as_ref()
            .map(|bundle| bundle.manifest_sha256.clone()),
        source_commit: intent
            .bundle
            .as_ref()
            .map(|bundle| bundle.source_commit.clone()),
        payload_sha256: intent
            .payload
            .as_ref()
            .map(|payload| payload.sha256.clone()),
    })
}
fn attempt_view(attempt: &NativeStartup) -> NativeAttemptView {
    let disposition = match &attempt.completed {
        None => NativeAttemptDisposition::Pending,
        Some(result) if result.rejection.is_some() => NativeAttemptDisposition::RejectedNoEffect,
        Some(result) if matches!(result.status.outcome, NativeBootOutcome::Selected { .. }) => {
            NativeAttemptDisposition::Selected
        }
        Some(_)
            if attempt
                .intent
                .as_ref()
                .is_some_and(|intent| intent.action == TransitionAction::Observe) =>
        {
            NativeAttemptDisposition::Refused
        }
        Some(_) => NativeAttemptDisposition::Unknown,
    };
    NativeAttemptView {
        boot_id: attempt.boot_id.clone(),
        config_revision: attempt.config_revision,
        operation: attempt.repair_op,
        implementation: implementation(attempt),
        disposition,
    }
}

/// Startup ownership can outlive this worker. Delivery must come from a live apply.
pub(crate) fn publish_journal(view: &mut NativeRuntime, journal: &Journal) {
    view.attempts = journal
        .native_attempts
        .iter()
        .map(|history| attempt_view(&history.attempt))
        .chain(journal.native_startup.iter().map(attempt_view))
        .collect();
}

#[cfg(test)]
pub(crate) fn selected_fixture(backend: NativeBackend) -> NativeRuntime {
    NativeRuntime {
        binding: NativeBinding::Running(Box::new(ActiveBackend {
            implementation: NativeSelection {
                backend,
                mode: SelectionMode::Adopted,
                filesystem_hiding: None,
            },
            policy: ApplyState::Applied(crate::runtime::native_id(backend, "wire", None)),
            attempt: None,
        })),
        boot: Some(NativeBootStatus {
            selection_evidence: None,
            selection_conflict: None,
            boot_id: "boot".into(),
            decided_epoch: 1,
            decided_at_ms: 1,
            updated_at_ms: 1,
            outcome: NativeBootOutcome::Selected {
                backend,
                mode: SelectionMode::Adopted,
                filesystem_hiding: None,
            },
            installed: vec![],
            live: vec![backend],
            staged: vec![],
            kmod: None,
            zygisk_targets: ZygiskTargets::NotInstalled,
            obsolete_modules: vec![],
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_protocol::hook_ids::Hook;
    fn state(backend: NativeBackend) -> StateSnapshot {
        let mut config = CanonicalConfig::default();
        config.apps.insert(
            "app".into(),
            AppConfig {
                native: NativeRole {
                    enabled: true,
                    kernel: None,
                    zygisk: None,
                },
                ..Default::default()
            },
        );
        let required = desired_hooks(&config, backend);
        let mut native = selected_fixture(backend);
        native.observation = NativeObservation {
            owner: ObservedOwner::Live(NativeRuntimeStatus {
                backend,
                kernel_version: 0x60100,
                installed_hooks: required,
                status_error: 0,
            }),
            ..Default::default()
        };
        native.record_delivery(
            native.policy(),
            DeliveryId::Command(OperationId(3)),
            7,
            None,
            None,
        );
        StateSnapshot {
            runtime: Runtime {
                native,
                ..Default::default()
            },
            config: Some(config),
            config_revision: 7,
            ..Default::default()
        }
    }
    fn status_mut(snapshot: &mut StateSnapshot) -> &mut NativeRuntimeStatus {
        let ObservedOwner::Live(status) = &mut snapshot.runtime.native.observation.owner else {
            panic!("test requires a live receiver")
        };
        status
    }

    #[test]
    fn legacy_kpm_does_not_need_the_bind_hook_but_missing_filters_still_count() {
        let mut snapshot = state(NativeBackend::Kpm);
        let status = status_mut(&mut snapshot);
        status.kernel_version = 0x413ff;
        status.installed_hooks = 0x3ff;
        let view = snapshot.native_view();
        assert_eq!(view.installed_hooks, Some(0x3ff));
        assert_eq!(view.required_hooks, Some(0x3ff));
        assert_eq!(view.missing_hooks, Some(0));
        assert_eq!(view.setup, NativeSetupHealth::SetupReady);

        status_mut(&mut snapshot).installed_hooks &= !Hook::DevIoctl.bit();
        assert_eq!(
            snapshot.native_view().missing_hooks,
            Some(Hook::DevIoctl.bit())
        );
        assert_eq!(
            snapshot.native_view().setup,
            NativeSetupHealth::PartialHooks
        );
        status_mut(&mut snapshot).installed_hooks = 0x3ff;
        for version in [0, 0x50300, 0x50401] {
            status_mut(&mut snapshot).kernel_version = version;
            assert_eq!(
                snapshot.native_view().missing_hooks,
                Some(Hook::SocketBindInterface.bit())
            );
            assert_eq!(
                snapshot.native_view().setup,
                NativeSetupHealth::PartialHooks
            );
        }
    }

    #[test]
    fn package_wait_is_distinct_from_failed_delivery_and_cannot_mask_a_conflict() {
        let mut s = state(NativeBackend::Builtin);
        s.runtime
            .native
            .invalidate(ApplyState::Unavailable(ApplyError::PackageInventory));
        assert_eq!(s.native_view().setup, NativeSetupHealth::WaitingForPackages);
        assert!(s.native_view().applied.is_none());
        status_mut(&mut s).backend = NativeBackend::Kmod;
        assert_eq!(s.native_view().setup, NativeSetupHealth::RuntimeConflict);
        status_mut(&mut s).backend = NativeBackend::Builtin;
        s.runtime
            .native
            .invalidate(ApplyState::Failed(ApplyError::NativeRejected));
        assert_eq!(s.native_view().setup, NativeSetupHealth::DeliveryFailed);
    }

    #[test]
    fn only_failed_current_selection_explains_provider_or_kpm_inventory_problems() {
        use NativeSetupHealth as H;
        let mut s = state(NativeBackend::Zygisk);
        s.runtime.native.binding = NativeBinding::Unbound;
        s.runtime.native.observation.owner = ObservedOwner::Absent;
        s.backend_choice = Some(BackendChoiceStatus {
            migration_offer: None,
            revision: 1,
            operation: Some(OperationId(1)),
            desired: BackendPreference::Zygisk,
            requested_in_boot: Some("prior".into()),
        });
        let boot = s.runtime.native.boot.as_mut().unwrap();
        boot.live.clear();
        boot.outcome = NativeBootOutcome::Unknown {
            detail: "unspecified".into(),
        };
        let mut evidence = crate::journal::selection_evidence_tests::fixture();
        boot.selection_evidence = Some(evidence.clone());
        assert_eq!(s.native_view().setup, H::NoSelection, "previous boot");
        evidence.boot_id = "boot".into();
        s.runtime.native.boot.as_mut().unwrap().selection_evidence = Some(evidence.clone());
        assert_eq!(s.native_view().setup, H::ZygiskUnconfirmed);
        s.backend_choice.as_mut().unwrap().requested_in_boot = Some("boot".into());
        assert_eq!(s.native_view().setup, H::NoSelection, "pending reboot");
        s.backend_choice.as_mut().unwrap().requested_in_boot = None;
        s.backend_choice.as_mut().unwrap().desired = BackendPreference::Auto;
        assert_eq!(
            s.native_view().setup,
            H::NoSelection,
            "Auto never requests Zygisk"
        );
        s.runtime.native.boot.as_mut().unwrap().outcome = NativeBootOutcome::NoBackend;
        s.runtime.native.observation.kpm_inventory_only = true;
        assert_eq!(s.native_view().setup, H::KpmManagementUnavailable);
        s.backend_choice.as_mut().unwrap().requested_in_boot = Some("boot".into());
        assert_eq!(s.native_view().setup, H::NoSelection);
        s.backend_choice.as_mut().unwrap().requested_in_boot = None;
        s.runtime.native.observation.kpm_inventory_only = false;
        assert_eq!(s.native_view().setup, H::NoSelection);
        s.runtime.native.boot.as_mut().unwrap().outcome = NativeBootOutcome::Unknown {
            detail: "unspecified".into(),
        };
        evidence.decision = NativeSelectionDecision::BlockedOwnership;
        s.runtime.native.boot.as_mut().unwrap().selection_evidence = Some(evidence);
        assert_eq!(s.native_view().setup, H::NoSelection);
        s.runtime.native.observation.owner = ObservedOwner::KpmUnavailable;
        assert_eq!(s.native_view().setup, H::KpmInventoryUnavailable);
        s.runtime.native.observation.owner = ObservedOwner::Conflict;
        assert_eq!(s.native_view().setup, H::RuntimeConflict);
        s.runtime.native = state(NativeBackend::Builtin).runtime.native;
        s.runtime.native.observation.kpm_observation_error = Some("secondary error".into());
        assert_eq!(s.native_view().setup, H::SetupReady);
    }

    #[test]
    fn builtin_override_never_replaces_the_stored_preference() {
        for desired in BackendPreference::OPTIONS {
            let choice = BackendChoiceStatus {
                migration_offer: None,
                revision: 7,
                operation: Some(OperationId(91)),
                desired,
                requested_in_boot: Some("earlier".into()),
            };
            let mut native = selected_fixture(NativeBackend::Builtin);
            let expected = if desired == BackendPreference::Auto {
                BackendChoiceStage::Current
            } else {
                BackendChoiceStage::BuiltinOverride
            };
            assert_eq!(choice.stage(&native), expected);
            assert!(
                choice
                    .options(&native)
                    .iter()
                    .all(|p| *p == BackendPreference::Auto)
            );
            let original = choice.capacity_backends(&native);
            assert_eq!(original.first(), Some(&NativeBackend::Builtin));
            native.invalidate(ApplyState::Failed(ApplyError::NativeRejected));
            assert_eq!(choice.stage(&native), BackendChoiceStage::Unverified);
            if let Some(backend) = desired.backend() {
                assert_eq!(original, [NativeBackend::Builtin, backend]);
                let restored = selected_fixture(backend);
                assert_eq!(choice.stage(&restored), BackendChoiceStage::Current);
                assert_eq!(choice.capacity_backends(&restored), [backend]);
            }
            assert_eq!(choice.desired, desired);
            assert_eq!(choice.revision, 7);
            assert_eq!(choice.operation, Some(OperationId(91)));
        }
    }

    #[test]
    fn current_state_joins_the_live_owner_and_observation_without_replaying_boot_history() {
        let mut native = NativeRuntime::default();
        assert_eq!(native.state(), NativeState::Initializing);
        let mut report = selected_fixture(NativeBackend::Builtin).boot.unwrap();
        native.boot = Some(report.clone());
        assert_eq!(
            native.state(),
            NativeState::Unknown(ObservationProblem::Startup)
        );
        assert_eq!(native.selected(), None);
        report.outcome = NativeBootOutcome::NoBackend;
        native.boot = Some(report.clone());
        assert_eq!(
            native.state(),
            NativeState::Inactive(InactiveReason::NoBackend)
        );
        report.outcome = NativeBootOutcome::MissingArtifact {
            backend: NativeBackend::Kmod,
            path: "unavailable".into(),
        };
        native.boot = Some(report);
        assert_eq!(
            native.state(),
            NativeState::Failed(BackendFailure::MissingArtifact)
        );
        native.binding = NativeBinding::Starting(NativeBackend::Kmod);
        assert_eq!(native.state(), NativeState::Starting(NativeBackend::Kmod));
        assert_eq!(native.applied(), None);

        let mut native = selected_fixture(NativeBackend::Builtin);
        let selected = native.receiver().unwrap().implementation;
        assert!(
            matches!(native.state(), NativeState::Running(active) if active.implementation == selected)
        );
        native.observe(NativeObservation {
            owner: ObservedOwner::Absent,
            ..Default::default()
        });
        assert_eq!(
            native.state(),
            NativeState::Inactive(InactiveReason::ReceiverLost)
        );
        assert_eq!(native.applied(), None);
        native.observe(NativeObservation {
            owner: ObservedOwner::KpmWithoutTelemetry,
            ..native.observation.clone()
        });
        assert_eq!(
            native.state(),
            NativeState::Conflict(BackendConflict::UnexpectedOwner(NativeBackend::Kpm))
        );
        assert_eq!(native.applied(), None);
        native.observe(NativeObservation {
            owner: ObservedOwner::Live(NativeRuntimeStatus {
                backend: NativeBackend::Builtin,
                kernel_version: 1,
                installed_hooks: 1,
                status_error: 0,
            }),
            kpm_observation_error: Some("unreadable inventory".into()),
            ..native.observation.clone()
        });
        assert_eq!(native.applied(), None);
        assert_eq!(
            native.policy(),
            ApplyState::Unavailable(ApplyError::ReceiverChanged)
        );
        let current = crate::runtime::native_id(NativeBackend::Builtin, "current", None);
        native.record_delivery(
            ApplyState::Applied(current),
            DeliveryId::Direct(1),
            8,
            Some(current),
            None,
        );
        assert_eq!(native.applied(), Some(NativeBackend::Builtin));
        native.bind(Some(selected));
        assert_eq!(
            native.policy(),
            ApplyState::Unknown,
            "even an identical new binding must reconcile"
        );
        assert_eq!(native.delivery(), None);
        let foreign = crate::runtime::native_id(NativeBackend::Kpm, "wire", None);
        native.record_delivery(
            ApplyState::Applied(foreign),
            DeliveryId::Direct(2),
            9,
            Some(foreign),
            None,
        );
        assert_eq!(
            native.policy(),
            ApplyState::Unavailable(ApplyError::ReceiverChanged)
        );
        assert_eq!(native.applied(), None);
        assert!(native.delivery().is_none());
    }

    #[test]
    fn builtin_display_and_required_policy_do_not_follow_installed_legacy_priority() {
        let mut snapshot = state(NativeBackend::Builtin);
        snapshot.runtime.native.observation.installed =
            vec![NativeBackend::Kmod, NativeBackend::Zygisk];
        snapshot.refresh_restart_scope();
        let view = snapshot.native_view();
        assert_eq!(
            view.displayed.as_ref().unwrap().backend,
            NativeBackend::Builtin
        );
        assert_eq!(
            view.displayed.as_ref().unwrap().source,
            NativeImplementationSource::Builtin
        );
        assert_eq!(view.setup, NativeSetupHealth::SetupReady);
        assert_eq!(view.missing_hooks, Some(0));
        let required = view.required_hooks;
        status_mut(&mut snapshot).installed_hooks = 0;
        snapshot.refresh_restart_scope();
        assert_eq!(snapshot.native_view().required_hooks, required);
        assert_eq!(
            snapshot.native_view().setup,
            NativeSetupHealth::PartialHooks
        );
    }
    #[test]
    fn new_config_unknown_delivery_and_runtime_failures_never_inherit_setup_success() {
        let initial = state(NativeBackend::Builtin);
        for change in 0..6 {
            let mut snapshot = initial.clone();
            match change {
                0 => snapshot.runtime.native.receiver_mut().unwrap().policy = ApplyState::Applying,
                1 => {
                    snapshot.runtime.native.receiver_mut().unwrap().policy =
                        ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown)
                }
                2 => {
                    snapshot.runtime.native.receiver_mut().unwrap().policy =
                        ApplyState::Failed(ApplyError::NativeRejected)
                }
                3 => {
                    snapshot.runtime.native.observation.owner =
                        ObservedOwner::KernelUnavailable("read failed".into())
                }
                4 => snapshot.runtime.native.receiver_mut().unwrap().policy = ApplyState::Unknown,
                _ => {
                    snapshot.mutation_held = true;
                    snapshot.held_resources = vec![ConfigPhase::Native];
                }
            }
            snapshot.refresh_restart_scope();
            assert_ne!(snapshot.native_view().setup, NativeSetupHealth::SetupReady);
            assert_ne!(
                snapshot.native_view().filesystem,
                NativeFilesystemSetup::Enabled
            );
        }
    }
    #[test]
    fn builtin_filesystem_is_policy_gated_and_missing_optional_coverage_is_not_hidden() {
        let mut snapshot = state(NativeBackend::Builtin);
        status_mut(&mut snapshot).installed_hooks |= Hook::FilesystemIfacePaths.bit();
        snapshot.refresh_restart_scope();
        assert_eq!(
            snapshot.native_view().filesystem,
            NativeFilesystemSetup::Disabled
        );
        snapshot
            .config
            .as_mut()
            .unwrap()
            .settings
            .optional_features
            .insert(crate::config_edit::FILESYSTEM_FEATURE.into());
        status_mut(&mut snapshot).installed_hooks &= !Hook::FilesystemIfacePaths.bit();
        snapshot.refresh_restart_scope();
        assert_eq!(
            snapshot.native_view().setup,
            NativeSetupHealth::PartialHooks
        );
        assert_eq!(
            snapshot.native_view().filesystem,
            NativeFilesystemSetup::SetupError
        );
        assert_ne!(
            snapshot.native_view().required_hooks.unwrap() & Hook::FilesystemIfacePaths.bit(),
            0
        );
    }
    #[test]
    fn zygisk_publication_with_no_legacy_module_is_not_absence_or_global_hook_success() {
        use NativeFilesystemSetup as Paths;
        use NativeSetupHealth as Health;
        use ZygiskPublication as Publication;
        let mut snapshot = state(NativeBackend::Zygisk);
        snapshot.runtime.native.observation.owner = ObservedOwner::Absent;
        snapshot.refresh_restart_scope();
        assert_eq!(
            snapshot.native_view().selected.as_ref().unwrap().backend,
            NativeBackend::Zygisk
        );
        assert_eq!(
            snapshot.native_view().displayed.as_ref().unwrap().backend,
            NativeBackend::Zygisk
        );
        assert!(snapshot.native_view().legacy_installed.is_empty());
        assert_eq!(snapshot.native_view().observed, None);
        assert_eq!(snapshot.native_view().installed_hooks, None);
        assert_eq!(snapshot.native_view().setup, Health::DeliveryUnknown);
        let native = &mut snapshot.runtime.native;
        native.boot.as_mut().unwrap().zygisk_targets = ZygiskTargets::Published;
        let grant = ZygiskAuthorizationRef {
            operation: 3,
            boot_id: "boot".into(),
            generation: 3,
            policy_sha256: native.delivery().unwrap().wire_sha256.unwrap(),
            directory_device: 1,
            directory_inode: 2,
        };
        native.zygisk_lifecycle = Some(ZygiskLifecycle::pending(grant, 1));
        for (publication, expected) in [
            (Publication::NotObserved, Health::DeliveryPending),
            (Publication::Absent, Health::DeliveryUnknown),
            (Publication::Unknown, Health::DeliveryUnknown),
            (Publication::PriorBoot, Health::DeliveryUnknown),
            (Publication::Different, Health::DeliveryUnknown),
            (Publication::Matching, Health::SetupReady),
        ] {
            snapshot
                .runtime
                .native
                .zygisk_lifecycle
                .as_mut()
                .unwrap()
                .publication = publication;
            assert_eq!(snapshot.native_view().setup, expected, "{publication:?}");
            if publication != Publication::Matching {
                assert_eq!(snapshot.native_view().filesystem, Paths::Unknown);
            }
        }
        assert!(snapshot.autonomous_assessment.is_none());
        assert_eq!(snapshot.native_view().filesystem, Paths::Disabled);
        snapshot
            .config
            .as_mut()
            .unwrap()
            .settings
            .optional_features
            .insert(crate::config_edit::FILESYSTEM_FEATURE.into());
        snapshot.refresh_restart_scope();
        let view = snapshot.native_view();
        assert_eq!(view.setup, Health::SetupReady);
        assert_eq!(view.filesystem, Paths::Enabled);
        assert!(matches!(
            view.policy,
            ApplyState::RestartRequired {
                scope: RestartScope::TargetApplications,
                ..
            }
        ));
        assert_eq!(view.installed_hooks, None);
        snapshot
            .runtime
            .native
            .boot
            .as_mut()
            .unwrap()
            .zygisk_targets = ZygiskTargets::Retired;
        assert_eq!(snapshot.native_view().setup, Health::DeliveryUnknown);
        assert_eq!(snapshot.native_view().filesystem, Paths::Unknown);
    }
    #[test]
    fn restart_scope_uses_the_bound_receiver_even_with_an_older_boot_report() {
        let mut snapshot = state(NativeBackend::Kmod);
        let config = snapshot.config.as_mut().unwrap();
        config
            .settings
            .optional_features
            .insert(crate::config_edit::FILESYSTEM_FEATURE.into());
        status_mut(&mut snapshot).installed_hooks &= !Hook::FilesystemIfacePaths.bit();
        for (requested, expected) in [
            (false, NativeFilesystemSetup::PendingEnable),
            (true, NativeFilesystemSetup::SetupError),
        ] {
            let active = snapshot.runtime.native.receiver_mut().unwrap();
            active.implementation.filesystem_hiding = Some(requested);
            snapshot.refresh_restart_scope();
            assert_eq!(snapshot.native_view().filesystem, expected);
            let policy = snapshot.runtime.native.policy();
            if requested {
                assert!(matches!(policy, ApplyState::Applied(_)));
            } else {
                assert!(matches!(
                    policy,
                    ApplyState::RestartRequired {
                        scope: RestartScope::Device,
                        ..
                    }
                ));
            }
        }
    }

    #[test]
    fn failed_same_revision_repair_without_wire_never_revives_an_older_confirmed_delivery() {
        for outcome in [
            ApplyState::Failed(ApplyError::NativeRejected),
            ApplyState::Uncertain(ApplyError::NativeOutcomeUnknown),
            ApplyState::Applying,
        ] {
            let mut snapshot = state(NativeBackend::Builtin);
            snapshot.runtime.native.record_delivery(
                outcome,
                DeliveryId::Command(OperationId(2)),
                7,
                None,
                None,
            );
            snapshot.refresh_restart_scope();
            let delivery = snapshot.runtime.native.delivery().unwrap();
            assert_eq!(delivery.id, DeliveryId::Command(OperationId(2)));
            assert_eq!(delivery.backend, None);
            assert_eq!(delivery.wire_sha256, None);
            assert_ne!(snapshot.native_view().setup, NativeSetupHealth::SetupReady);
            assert_eq!(
                snapshot.native_view().filesystem,
                NativeFilesystemSetup::Unknown
            );
        }
    }
    #[test]
    fn pruning_receipts_preserves_current_worker_delivery_and_required_hooks() {
        let mut snapshot = state(NativeBackend::Builtin);
        snapshot.refresh_restart_scope();
        let required = snapshot.native_view().required_hooks;
        publish_journal(&mut snapshot.runtime.native, &Journal::default());
        snapshot.refresh_restart_scope();
        assert_eq!(snapshot.native_view().required_hooks, required);
        assert_eq!(
            snapshot.runtime.native.delivery().unwrap().id,
            DeliveryId::Command(OperationId(3))
        );
        assert_eq!(snapshot.native_view().setup, NativeSetupHealth::SetupReady);
    }
    #[test]
    fn observed_only_runtime_does_not_borrow_bundled_payload_provenance_from_a_previous_attempt() {
        let mut snapshot = state(NativeBackend::Kpm);
        snapshot.runtime.native.bind(None);
        snapshot.runtime.native.boot = None;
        snapshot.runtime.native.attempts.push(NativeAttemptView {
            boot_id: "same-boot".into(),
            config_revision: 7,
            operation: None,
            implementation: Some(NativeImplementation {
                backend: NativeBackend::Kpm,
                source: NativeImplementationSource::Bundled,
                manifest_sha256: Some("a".repeat(64)),
                source_commit: Some("b".repeat(40)),
                payload_sha256: Some("c".repeat(64)),
            }),
            disposition: NativeAttemptDisposition::Selected,
        });
        snapshot.refresh_restart_scope();
        let display = snapshot.native_view().displayed.unwrap();
        assert_eq!(display.backend, NativeBackend::Kpm);
        assert_eq!(display.source, NativeImplementationSource::Unknown);
        assert_eq!(display.payload_sha256, None);
        assert_ne!(snapshot.native_view().setup, NativeSetupHealth::SetupReady);
    }
    #[test]
    fn conflicting_observed_family_cannot_supply_selected_policy_coverage() {
        let mut snapshot = state(NativeBackend::Builtin);
        status_mut(&mut snapshot).backend = NativeBackend::Kpm;
        snapshot.refresh_restart_scope();
        assert_eq!(
            snapshot.native_view().setup,
            NativeSetupHealth::RuntimeConflict
        );
        assert_eq!(snapshot.native_view().installed_hooks, None);
        assert_eq!(snapshot.native_view().missing_hooks, None);
        assert_eq!(
            snapshot.native_view().filesystem,
            NativeFilesystemSetup::Unknown
        );
    }
    #[test]
    fn chosen_bundled_source_is_bound_to_completed_current_boot_attempt() {
        use crate::native_boot::prepared::{BundleIdentity, PayloadIdentity, TransitionIntent};
        let mut snapshot = state(NativeBackend::Kmod);
        let status = NativeBootStatus {
            selection_evidence: None,
            selection_conflict: None,
            boot_id: "boot".into(),
            decided_epoch: 1,
            decided_at_ms: 1,
            updated_at_ms: 2,
            outcome: NativeBootOutcome::Selected {
                backend: NativeBackend::Kmod,
                mode: SelectionMode::Loaded,
                filesystem_hiding: Some(false),
            },
            installed: vec![],
            live: vec![],
            staged: vec![],
            kmod: None,
            zygisk_targets: ZygiskTargets::NotInstalled,
            obsolete_modules: vec![],
        };
        snapshot.runtime.native.boot = Some(status.clone());
        let startup = NativeStartup {
            boot_id: "boot".into(),
            config_revision: 7,
            filesystem_hiding: false,
            repair_op: Some(OperationId(3)),
            intent: Some(TransitionIntent {
                selection_evidence: None,
                boot_id: "boot".into(),
                filesystem_hiding: false,
                action: TransitionAction::Load(crate::native_boot::LoadableKernelBackend::Kmod),
                payload: Some(PayloadIdentity {
                    source: "/payload".into(),
                    sha256: "c".repeat(64),
                    bytes: 123,
                    init_contract: Some(1),
                }),
                bundle: Some(BundleIdentity {
                    zygisk_recipient: None,
                    manifest_file_sha256: None,
                    root: "/bundle".into(),
                    manifest_sha256: "a".repeat(64),
                    source_commit: "b".repeat(40),
                    root_identity: Some((1, 2)),
                    wire: "frozen-wire".into(),
                }),
                retire_zygisk: None,
                retire_directory_identity: None,
            }),
            completed: Some(crate::journal::NativeStartupResult {
                status,
                selection: None,
                rejection: None,
            }),
        };
        let mut journal = Journal {
            native_startup: Some(startup.clone()),
            ..Default::default()
        };
        publish_journal(&mut snapshot.runtime.native, &journal);
        snapshot.refresh_restart_scope();
        let selected = snapshot.native_view().selected.unwrap();
        assert_eq!(selected.source, NativeImplementationSource::Bundled);
        assert_eq!(selected.payload_sha256, Some("c".repeat(64)));
        assert_eq!(selected.manifest_sha256, Some("a".repeat(64)));
        assert_eq!(
            snapshot.runtime.native.attempts[0].disposition,
            NativeAttemptDisposition::Selected
        );
        // Prepared-but-not-completed and another boot cannot claim loaded bytes.
        for (boot, completed) in [("boot", None), ("other-boot", startup.completed.clone())] {
            let attempt = journal.native_startup.as_mut().unwrap();
            attempt.boot_id = boot.into();
            attempt.completed = completed;
            publish_journal(&mut snapshot.runtime.native, &journal);
            snapshot.refresh_restart_scope();
            assert_eq!(
                snapshot.native_view().selected.as_ref().unwrap().source,
                NativeImplementationSource::Unknown
            );
        }
    }
}
