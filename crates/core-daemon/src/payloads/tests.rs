use super::selection::*;
use super::*;
use std::fs;
use std::os::unix::fs::symlink;
use vpnhide_core_rpc::NativeBackend as B;

pub(super) use vpnhide_artifact_model::fixtures::manifest;
fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let manifest = manifest();
    for p in &manifest.payloads {
        let path = root.path().join(p.implementation.relative_path().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"payload").unwrap();
    }
    fs::write(
        root.path().join("payloads/manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    root
}
#[test]
fn complete_manifest_roundtrip_and_pinned_bytes() {
    let root = fixture();
    let mut catalog = Catalog::open(root.path()).unwrap();
    catalog.manifest.require_complete().unwrap();
    let file = &mut catalog.payloads[0];
    let path = root
        .path()
        .join(file.metadata.implementation.relative_path().unwrap());
    fs::rename(&path, path.with_extension("old")).unwrap();
    fs::write(path, b"replacement").unwrap();
    let mut bytes = Vec::new();
    file.file.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"payload");
}

#[test]
fn rejecting_a_nonregular_member_does_not_open_the_fifo() {
    use std::os::fd::{AsRawFd, FromRawFd};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("fifo");
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    assert!(raw >= 0);
    let notify = unsafe { File::from_raw_fd(raw) };
    assert!(
        unsafe { libc::inotify_add_watch(notify.as_raw_fd(), name.as_ptr(), libc::IN_OPEN) } >= 0
    );
    assert!(open_beneath(&File::open(root.path()).unwrap(), "fifo").is_err());
    let mut bytes = [0u8; 256];
    assert_eq!(
        unsafe { libc::read(notify.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn catalog_rechecks_advertised_capability_against_the_exact_hashed_elf() {
    let root = fixture();
    let mut manifest = manifest();
    manifest.payloads[0].preflight_protocol = Some(1);
    // Digest-valid old payloads still cannot inherit a new advertised protocol.
    fs::write(
        root.path().join("payloads/manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    assert!(Catalog::open(root.path()).is_err());
    let elf = include_bytes!("../../../../fixtures/payloads/init-contract.elf").to_vec();
    let payload = &mut manifest.payloads[0];
    payload.bytes = elf.len() as u64;
    payload.sha256 = format!("{:x}", Sha256::digest(&elf));
    fs::write(
        root.path()
            .join(payload.implementation.relative_path().unwrap()),
        elf,
    )
    .unwrap();
    fs::write(
        root.path().join("payloads/manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    assert!(Catalog::open(root.path()).is_ok());
    manifest.payloads.last_mut().unwrap().preflight_protocol = Some(1);
    assert!(manifest.validate().is_err());
}
#[test]
fn reject_corruption_missing_and_nonregular_payloads() {
    for variant in 0..4 {
        let root = fixture();
        let path = root.path().join("payloads/kpm/arm64/vpnhide.kpm");
        match variant {
            0 => fs::write(&path, b"changed").unwrap(),
            1 => fs::remove_file(&path).unwrap(),
            2 => {
                fs::remove_file(&path).unwrap();
                fs::create_dir(&path).unwrap();
            }
            _ => {
                fs::write(&path, b"longer payload").unwrap();
            }
        }
        assert!(Catalog::open(root.path()).is_err());
    }
}
#[test]
fn reject_leaf_parent_and_manifest_symlinks() {
    for relative in [
        "payloads/kpm/arm64/vpnhide.kpm",
        "payloads/kpm",
        "payloads/manifest.json",
    ] {
        let root = fixture();
        let path = root.path().join(relative);
        let target = path.with_extension("real");
        fs::rename(&path, &target).unwrap();
        symlink(&target, &path).unwrap();
        assert!(Catalog::open(root.path()).is_err(), "{relative}");
    }
}
fn device() -> Capabilities {
    Capabilities {
        module_evidence: Default::default(),
        kernel_machine: "aarch64".into(),
        abi: Abi::Arm64,
        kernel_release: "6.1.157-android14".into(),
        builtin: Runtime::Absent,
        module_loading: Runtime::Ready,
        kpm: Runtime::Ready,
        zygisk: Runtime::Ready,
        needs_arm32_zygisk: true,
        ownership: Ownership::Clear,
    }
}
fn policy() -> Policy {
    Policy {
        resolved: true,
        targets: 160,
        wire_bytes: 1023,
        default_mask: 0,
        required_hooks: 3,
    }
}
fn support() -> Vec<(B, Support)> {
    [B::Builtin, B::Kmod, B::Kpm, B::Zygisk]
        .map(|b| {
            (
                b,
                Support {
                    hooks: 3,
                    target_capacity: 160,
                    wire_capacity: 1023,
                    default_mask: b != B::Zygisk,
                },
            )
        })
        .to_vec()
}
#[test]
fn fresh_auto_prefers_builtin_then_kmod_then_ready_kpm() {
    let mut d = device();
    for (expected, disable) in [
        (Decision::Select(B::Builtin), None),
        (Decision::Select(B::Kmod), Some(B::Builtin)),
        (Decision::Select(B::Kpm), Some(B::Kmod)),
        (Decision::NoEligibleCandidate, Some(B::Kpm)),
    ] {
        if disable.is_none() {
            d.builtin = Runtime::Ready;
        }
        match disable {
            Some(B::Builtin) => d.builtin = Runtime::Absent,
            Some(B::Kmod) => d.module_loading = Runtime::Unsupported,
            Some(B::Kpm) => d.kpm = Runtime::AuthenticationRequired,
            _ => {}
        }
        let mut m = manifest();
        m.payloads.reverse();
        assert_eq!(
            assess(&m, &d, policy(), &support()).unwrap().decision,
            expected
        );
    }
}
#[test]
fn residual_effects_block_selection_even_with_all_payloads() {
    for owner in [
        Ownership::Unknown,
        Ownership::Foreign,
        Ownership::Resident(B::Kmod),
        Ownership::Resident(B::Builtin),
        Ownership::Resident(B::Kpm),
        Ownership::Resident(B::Zygisk),
    ] {
        let mut d = device();
        d.ownership = owner;
        let expected = match owner {
            Ownership::Resident(b) => Decision::ReconcileResident(b),
            _ => Decision::BlockedOwnership,
        };
        assert_eq!(
            assess(&manifest(), &d, policy(), &support())
                .unwrap()
                .decision,
            expected
        );
    }
}
#[test]
fn policy_is_never_truncated_or_invented() {
    for reason in [
        Rejection::PolicyUnresolved,
        Rejection::TargetCapacity,
        Rejection::WireCapacity,
        Rejection::RequiredHooksMissing,
    ] {
        let mut p = policy();
        match reason {
            Rejection::PolicyUnresolved => p.resolved = false,
            Rejection::TargetCapacity => p.targets += 1,
            Rejection::WireCapacity => p.wire_bytes += 1,
            _ => p.required_hooks = 4,
        }
        let report = assess(&manifest(), &device(), p, &support()).unwrap();
        assert_eq!(report.decision, Decision::NoEligibleCandidate);
        assert_eq!(report.candidates[1].eligibility, Err(reason));
    }
}
#[test]
fn zygisk_requires_all_needed_abis_and_rejects_default_mask() {
    let mut d = device();
    d.module_loading = Runtime::Absent;
    d.kpm = Runtime::Absent;
    let mut m = manifest();
    m.payloads.pop();
    let missing_abi = assess(&m, &d, policy(), &support()).unwrap();
    assert_eq!(missing_abi.decision, Decision::NoEligibleCandidate);
    assert_eq!(
        missing_abi.candidates[3].eligibility,
        Err(Rejection::MissingPayload)
    );
    d.needs_arm32_zygisk = false;
    let complete = assess(&m, &d, policy(), &support()).unwrap();
    assert_eq!(complete.decision, Decision::NoEligibleCandidate);
    assert!(complete.candidates[3].eligibility.is_ok());
    let mut p = policy();
    p.default_mask = 1;
    assert_eq!(
        assess(&m, &d, p, &support()).unwrap().candidates[3].eligibility,
        Err(Rejection::DefaultMaskUnsupported)
    );
}
#[test]
fn arm32_core_reports_zygisk_eligibility_without_automatic_selection_or_kernel_payloads() {
    let mut d = device();
    d.abi = Abi::Arm32;
    d.kernel_release = "6.1.157-android14".into();
    let m = manifest();
    let report = assess(&m, &d, policy(), &support()).unwrap();
    assert_eq!(
        report.candidates[1].eligibility,
        Err(Rejection::WrongArchitecture)
    );
    assert_eq!(
        report.candidates[2].eligibility,
        Err(Rejection::WrongArchitecture)
    );
    assert_eq!(report.decision, Decision::NoEligibleCandidate);
    assert!(report.candidates[3].eligibility.is_ok());
    assert_eq!(report.candidates[3].payload_indices.len(), 1);
    let index = report.candidates[3].payload_indices[0];
    assert_eq!(
        m.payloads[index].implementation,
        PayloadKind::Zygisk { abi: Abi::Arm32 }
    );
    let mut incomplete = m;
    incomplete
        .payloads
        .retain(|p| p.implementation != PayloadKind::Zygisk { abi: Abi::Arm32 });
    assert_eq!(
        assess(&incomplete, &d, policy(), &support())
            .unwrap()
            .decision,
        Decision::NoEligibleCandidate
    );
}
#[test]
fn runtime_and_kmi_uncertainty_are_not_capabilities() {
    let mut d = device();
    d.kernel_release.clear();
    d.kpm = Runtime::Unknown;
    d.zygisk = Runtime::AuthenticationRequired;
    let r = assess(&manifest(), &d, policy(), &support()).unwrap();
    assert_eq!(r.decision, Decision::NoEligibleCandidate);
    assert_eq!(r.candidates[1].eligibility, Err(Rejection::UnknownKmi));
    assert_eq!(r.candidates[2].eligibility, Err(Rejection::RuntimeUnknown));
    d.kernel_release = "6.18.0-android17".into();
    assert_eq!(
        assess(&manifest(), &d, policy(), &support())
            .unwrap()
            .candidates[1]
            .eligibility,
        Err(Rejection::NoMatchingKmi)
    );
}

#[test]
fn android16_generation_excludes_only_incompatible_profiles() {
    let mut d = device();
    // A complete scan is not guaranteed on a phone with many live modules.
    d.module_evidence.incomplete = true;
    let mut catalog = manifest();
    for (release, profile) in [
        ("6.12.81-android16-6-gabcdef-4k", "android16-6.12"),
        ("6.12.97-android16-7-gabcdef-4k", "android16-6.12-kg7"),
        ("6.12.97-android16-6-custom", "android16-6.12"),
    ] {
        catalog.payloads.reverse();
        d.kernel_release = release.into();
        let report = assess(&catalog, &d, policy(), &support()).unwrap();
        assert_eq!(report.decision, Decision::Select(B::Kmod));
        let indices = &report.candidates[1].payload_indices;
        assert_eq!(indices.len(), 1);
        assert_eq!(
            catalog.payloads[indices[0]].implementation,
            PayloadKind::Kmod {
                kmi: profile.into()
            }
        );
    }
    for release in ["6.12.38-android16-5-gabc", "6.12.99-android16-8"] {
        d.kernel_release = release.into();
        let report = assess(&catalog, &d, policy(), &support()).unwrap();
        assert_eq!(
            report.candidates[1].eligibility,
            Err(Rejection::NoMatchingKmi)
        );
    }
    for release in [
        "6.12.97-custom",
        "6.12.97-android16",
        "6.12.97-android16-custom-7",
        "6.12.97-android16-7a",
    ] {
        d.kernel_release = release.into();
        let report = assess(&catalog, &d, policy(), &support()).unwrap();
        assert_eq!(
            report.candidates[1].eligibility,
            Err(Rejection::AmbiguousKmi)
        );
    }
}

#[test]
fn current_module_quorum_reaches_selection_without_relaxing_architecture_or_conflict_checks() {
    use super::standard_modules::{BoundModule, Observation};
    let mut d = device();
    d.kernel_release = "5.15.123-custom".into();
    d.module_evidence = Observation {
        modules: [("wifi", 'a'), ("ksu_next", 'b')]
            .into_iter()
            .map(|(name, digest)| BoundModule {
                source: format!("/vendor_dlkm/lib/modules/{name}.ko").into(),
                sha256: digest.to_string().repeat(64),
                metadata: super::elf::ModuleMetadata {
                    name: name.into(),
                    vermagic: "5.15.123-android13 SMP aarch64".into(),
                    srcversion: None,
                    build_id: Some(vec![1, 2, 3, 4]),
                },
            })
            .collect(),
        ..Default::default()
    };
    let assessment = assess(&manifest(), &d, policy(), &support()).unwrap();
    assert_eq!(assessment.decision, Decision::Select(B::Kmod));
    assert_eq!(assessment.candidates[1].payload_indices.len(), 1);
    assert_eq!(
        assessment.kmi.module_hint.as_deref(),
        Some("android13-5.15")
    );
    for machine in ["", "armv7l"] {
        d.kernel_machine = machine.into();
        assert_eq!(
            assess(&manifest(), &d, policy(), &support())
                .unwrap()
                .decision,
            Decision::NoEligibleCandidate
        );
    }
    d.kernel_machine = "aarch64".into();
    d.module_evidence.modules[0].metadata.vermagic = "5.15.123-android14 SMP aarch64".into();
    let conflict = assess(&manifest(), &d, policy(), &support()).unwrap();
    // Conflicting kmod metadata does not disqualify an independently ready KPM.
    assert_eq!(conflict.decision, Decision::Select(B::Kpm));
    d.kpm = Runtime::Absent;
    assert_eq!(
        assess(&manifest(), &d, policy(), &support())
            .unwrap()
            .decision,
        Decision::NoEligibleCandidate
    );
    assert_eq!(
        conflict.candidates[1].eligibility,
        Err(Rejection::ConflictingKmiEvidence)
    );
}

#[test]
fn numbered_gki_release_selects_the_right_branch_for_auto_and_manual_kmod() {
    use vpnhide_core_rpc::BackendChoice;
    let mut device = device();
    device.kpm = Runtime::Absent;
    // A vendor tree may fill the evidence buffer without a single Android tag.
    device.module_evidence.incomplete = true;
    for (release, expected) in [
        ("5.15.197-android13-2-gabc-ab123", "android13-5.15"),
        ("5.15.216-android14-11", "android14-5.15"),
        ("5.10.149-android12-9-gabcd", "android12-5.10"),
        ("5.10.269-android13-0", "android13-5.10"),
    ] {
        device.kernel_release = release.into();
        let mut catalog = manifest();
        for choice in [
            BackendChoice::Auto,
            BackendChoice::Fixed { backend: B::Kmod },
        ] {
            catalog.payloads.reverse();
            let report = assess_choice(
                &catalog,
                &device,
                &[(B::Kmod, policy())],
                &support(),
                choice,
                None,
            )
            .unwrap();
            assert_eq!(report.decision, Decision::Select(B::Kmod), "{release}");
            let [index] = report.candidates[1].payload_indices[..] else {
                panic!("{release}")
            };
            assert_eq!(
                catalog.payloads[index].implementation,
                PayloadKind::Kmod {
                    kmi: expected.into()
                }
            );
        }
    }
}

#[test]
fn malformed_or_conflicting_gki_labels_cannot_choose_a_kernel_branch() {
    let mut device = device();
    device.kpm = Runtime::Absent;
    for release in [
        "5.15.197-custom-android13-2",
        "5.15.197-android13-2a",
        "5.15.197-android13-02",
        "5.15.197-android13-2-android14",
        "5.15.197-android16-2",
        "5.15-android13-2",
    ] {
        device.kernel_release = release.into();
        assert_eq!(
            assess(&manifest(), &device, policy(), &support())
                .unwrap()
                .decision,
            Decision::NoEligibleCandidate,
            "{release}"
        );
    }
}

#[test]
fn ambiguous_kmi_is_never_selected_by_uname_hint_or_catalog_order() {
    let mut device = device();
    device.kernel_release = "5.15.104-android14-custom".into();
    for reverse in [false, true] {
        let mut manifest = manifest();
        if reverse {
            manifest.payloads.reverse();
        }
        let report = assess(&manifest, &device, policy(), &support()).unwrap();
        assert_eq!(report.kmi.candidates.len(), 2);
        assert_eq!(report.candidates[1].payload_indices.len(), 2);
        assert_eq!(
            report.candidates[1].eligibility,
            Err(Rejection::AmbiguousKmi)
        );
        assert_eq!(report.decision, Decision::Select(B::Kpm));
        device.ownership = Ownership::Resident(B::Kmod);
        let report = assess(&manifest, &device, policy(), &support()).unwrap();
        // Ambiguous replacement artifacts cannot select a new load, but do not
        // invalidate a separately observed compatible resident endpoint.
        assert!(super::device::resident_eligible(&report, B::Kmod));
        device.ownership = Ownership::Clear;
    }
    device.kernel_release = "6.1.157".into();
    assert_eq!(
        assess(&manifest(), &device, policy(), &support())
            .unwrap()
            .decision,
        Decision::Select(B::Kmod)
    );
    for release in ["6.1.157-android13", "6.1.157-android14-android14"] {
        device.kernel_release = release.into();
        assert_eq!(
            assess(&manifest(), &device, policy(), &support())
                .unwrap()
                .candidates[1]
                .eligibility,
            Err(Rejection::ConflictingKmiEvidence)
        );
    }
}
#[test]
fn resident_kernel_reconfiguration_uses_endpoint_evidence_not_new_load_admission() {
    for backend in [B::Builtin, B::Kmod, B::Kpm] {
        let mut device = device();
        device.ownership = Ownership::Resident(backend);
        device.abi = Abi::Arm32;
        device.kernel_release = "unknown-vendor".into();
        device.kernel_machine.clear();
        device.builtin = Runtime::Unknown;
        device.module_loading = Runtime::Unsupported;
        device.kpm = Runtime::AuthenticationRequired;
        let report = assess(&manifest(), &device, policy(), &support()).unwrap();
        assert_eq!(report.decision, Decision::ReconcileResident(backend));
        assert!(super::device::resident_eligible(&report, backend));

        for evidence in [
            vec![],
            support()
                .into_iter()
                .filter(|(b, _)| *b != backend)
                .collect(),
        ] {
            let report = assess(&manifest(), &device, policy(), &evidence).unwrap();
            assert!(!super::device::resident_eligible(&report, backend));
        }
        for invalid in [
            Policy {
                resolved: false,
                ..policy()
            },
            Policy {
                required_hooks: 4,
                ..policy()
            },
            Policy {
                targets: 161,
                ..policy()
            },
            Policy {
                wire_bytes: 1024,
                ..policy()
            },
        ] {
            let report = assess(&manifest(), &device, invalid, &support()).unwrap();
            assert!(!super::device::resident_eligible(&report, backend));
        }
        device.ownership = Ownership::Clear;
        assert_eq!(
            assess(&manifest(), &device, policy(), &support())
                .unwrap()
                .decision,
            Decision::NoEligibleCandidate
        );
    }
}

#[test]
fn arm32_and_missing_evidence_fail_closed() {
    let mut d = device();
    d.abi = Abi::Arm32;
    let r = assess(&manifest(), &d, policy(), &support()).unwrap();
    assert_eq!(
        r.candidates[1].eligibility,
        Err(Rejection::WrongArchitecture)
    );
    assert_eq!(
        r.candidates[2].eligibility,
        Err(Rejection::WrongArchitecture)
    );
    assert_eq!(r.decision, Decision::NoEligibleCandidate);
    assert_eq!(
        assess(&manifest(), &d, policy(), &[]).unwrap().decision,
        Decision::NoEligibleCandidate
    );
}

#[test]
fn independent_golden_bundle_matches_runtime_catalog_with_inert_autoload() {
    let root = tempfile::tempdir().unwrap();
    vpnhide_artifact_model::fixtures::write_bundle_tree(root.path()).unwrap();
    let catalog = Catalog::open(root.path()).unwrap();
    catalog.manifest.require_complete().unwrap();
    assert_eq!(catalog.payloads.len(), 10);
    assert!(crate::zygisk::ZygiskTarget::open(root.path()).is_ok());
    assert!(!root.path().join("zygisk-activation.txt").exists());
    assert!(!root.path().join("targets.txt").exists());
    assert_eq!(catalog.manifest.bundle_commit, "a".repeat(40));
}

#[test]
fn candidate_specific_projections_preserve_distinct_hook_spaces_and_refuse_gaps() {
    let mut device = device();
    device.module_loading = Runtime::Unsupported;
    device.kpm = Runtime::Absent;
    let mut zygisk = policy();
    zygisk.required_hooks = vpnhide_protocol::hook_ids::Hook::ZygiskIoctl.bit();
    let mut support = support();
    support
        .iter_mut()
        .find(|(b, _)| *b == B::Zygisk)
        .unwrap()
        .1
        .hooks = zygisk.required_hooks;
    let mut projections = vec![(B::Kmod, policy()), (B::Zygisk, zygisk)];
    assert_eq!(
        assess_projected(&manifest(), &device, &projections, &support)
            .unwrap()
            .decision,
        Decision::NoEligibleCandidate
    );
    assert_eq!(
        assess(&manifest(), &device, policy(), &support)
            .unwrap()
            .decision,
        Decision::NoEligibleCandidate
    );
    assert!(
        assess_projected(&manifest(), &device, &projections, &support)
            .unwrap()
            .candidates[3]
            .eligibility
            .is_ok()
    );
    projections.push((B::Zygisk, zygisk));
    let duplicate = assess_projected(&manifest(), &device, &projections, &support).unwrap();
    assert_eq!(
        duplicate.candidates[3].eligibility,
        Err(Rejection::PolicyUnresolved)
    );
    projections.pop();
    projections[1].1.default_mask = zygisk.required_hooks;
    assert_eq!(
        assess_projected(&manifest(), &device, &projections, &support)
            .unwrap()
            .candidates[3]
            .eligibility,
        Err(Rejection::DefaultMaskUnsupported)
    );
    projections.pop();
    assert_eq!(
        assess_projected(&manifest(), &device, &projections, &support)
            .unwrap()
            .candidates[3]
            .eligibility,
        Err(Rejection::PolicyUnresolved)
    );
}

#[test]
fn passive_core_catalog_keeps_both_abis_without_becoming_an_autoload_recipient() {
    let root = tempfile::tempdir().unwrap();
    vpnhide_artifact_model::fixtures::write_passive_bundle_tree(root.path()).unwrap();
    let catalog = Catalog::open(root.path()).unwrap();
    catalog.manifest.require_complete().unwrap();
    assert_eq!(
        catalog
            .payloads
            .iter()
            .filter(|p| matches!(p.metadata.implementation, PayloadKind::Zygisk { .. }))
            .count(),
        2
    );
    assert!(std::fs::symlink_metadata(root.path().join("zygisk")).is_err());
    assert!(crate::zygisk::ZygiskTarget::open(root.path()).is_err());
}

#[test]
fn fixed_choice_has_no_cross_family_substitution_and_residency_still_wins() {
    use vpnhide_core_rpc::BackendChoice;
    let mut d = device();
    let requirements: Vec<_> = [B::Builtin, B::Kmod, B::Kpm, B::Zygisk]
        .map(|b| (b, policy()))
        .to_vec();
    for backend in [B::Kpm, B::Zygisk, B::Kmod] {
        let choice = BackendChoice::Fixed { backend };
        assert_eq!(
            assess_choice(&manifest(), &d, &requirements, &support(), choice, None)
                .unwrap()
                .decision,
            Decision::Select(backend)
        );
        d.ownership = Ownership::Resident(B::Kmod);
        assert_eq!(
            assess_choice(&manifest(), &d, &requirements, &support(), choice, None)
                .unwrap()
                .decision,
            Decision::ReconcileResident(B::Kmod)
        );
        d.ownership = Ownership::Unknown;
        assert_eq!(
            assess_choice(&manifest(), &d, &requirements, &support(), choice, None)
                .unwrap()
                .decision,
            Decision::BlockedOwnership
        );
        d.ownership = Ownership::Clear;
    }
    d.kpm = Runtime::AuthenticationRequired;
    assert_eq!(
        assess_choice(
            &manifest(),
            &d,
            &requirements,
            &support(),
            BackendChoice::Fixed { backend: B::Kpm },
            None
        )
        .unwrap()
        .decision,
        Decision::NoEligibleCandidate
    );
}
