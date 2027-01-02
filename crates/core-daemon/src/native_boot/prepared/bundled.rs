//! The production catalog-to-prepared boundary. No loader or policy writes occur here.
use super::*;
use crate::payloads::{
    Catalog, Manifest,
    selection::{self, Capabilities, Decision, Policy, Runtime, Support},
};
use vpnhide_activator::PackageUidMap;
use vpnhide_core_rpc::CanonicalConfig;
use vpnhide_protocol::hook_ids::*;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleIdentity {
    pub root: PathBuf,
    pub manifest_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_file_sha256: Option<String>,
    pub source_commit: String,
    #[serde(default)]
    pub root_identity: Option<(u64, u64)>,
    pub wire: String,
    /// Independent managed recipient, frozen before any authority is admitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zygisk_recipient: Option<ZygiskRecipientBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZygiskRecipientBinding {
    pub path: PathBuf,
    pub image: crate::maintenance::zygisk_projection::ProjectionImage,
}
impl BundleIdentity {
    pub(crate) fn valid_recipient(&self) -> bool {
        self.zygisk_recipient.as_ref().is_none_or(|recipient| {
            self.root_identity.is_some_and(|(_, inode)| inode > 0)
                && self.root.is_absolute()
                && self
                    .root
                    .file_name()
                    .is_some_and(|name| name == "vpnhide_core")
                && self
                    .root
                    .parent()
                    .map(|p| p.join(vpnhide_protocol::zygisk_activation::MANAGED_MODULE_ID))
                    .as_ref()
                    == Some(&recipient.path)
                && recipient.image.descriptor.validate().is_ok()
                && recipient.image.valid_for(&recipient.image.descriptor)
                && recipient.image.descriptor.source_commit == self.source_commit
                && recipient.image.descriptor.manifest_sha256 == self.manifest_sha256
                && self.manifest_file_sha256.as_ref()
                    == Some(&recipient.image.descriptor.manifest_file_sha256)
        })
    }
    pub(crate) fn recipient(&self) -> (&Path, Option<(u64, u64)>) {
        self.zygisk_recipient
            .as_ref()
            .map_or((self.root.as_path(), self.root_identity), |r| {
                (r.path.as_path(), Some(r.image.directory))
            })
    }
}

pub(crate) fn manifest_digest(manifest: &Manifest) -> String {
    hex::encode(Sha256::digest(
        serde_json::to_vec(manifest).expect("manifest serialization"),
    ))
}

pub(super) fn active_root(env: &NativeEnv) -> Result<Option<PathBuf>, String> {
    let Some(modules) = &env.modules else {
        return Ok(None);
    };
    let root = modules.join("vpnhide_core");
    match fs::symlink_metadata(root.join("payloads/manifest.json")) {
        Ok(_) => Ok(Some(root)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot inspect active payload catalog: {e}")),
    }
}

/// The installed recipient can accept a policy without launching a test app.
/// The ordinary Android self-test measures hook coverage after publication.
fn zygisk_recipient(env: &NativeEnv, catalog: &Catalog) -> Runtime {
    if env
        .zygisk_installation
        .as_ref()
        .is_some_and(|installation| installation.verified_recipient(catalog).is_ok())
    {
        Runtime::Ready
    } else {
        Runtime::Unknown
    }
}

fn observe_support(
    env: &NativeEnv,
    facts: &ScanFacts,
    client: Option<&CoreKpm>,
    zygisk: Runtime,
) -> (Capabilities, Vec<(NativeBackend, Support)>) {
    let capabilities = crate::payloads::device::observe(env, facts, zygisk);
    let mut support = vec![
        (
            NativeBackend::Kmod,
            compiled(KERNEL_HOOK_MASK | KMOD_HOOK_MASK, 65536, true),
        ),
        (
            NativeBackend::Kpm,
            compiled(
                KERNEL_HOOK_MASK | KPM_HOOK_MASK,
                (vpnhide_protocol::KPM_ARGS_LEN - 1) as u32,
                true,
            ),
        ),
        (
            NativeBackend::Zygisk,
            compiled(ZYGISK_HOOK_MASK, 65536, false),
        ),
    ];
    let kernel_backend = match facts.kernel {
        KernelFact::Builtin => Some(NativeBackend::Builtin),
        KernelFact::Kmod => Some(NativeBackend::Kmod),
        _ => None,
    };
    if let Some(backend) = kernel_backend {
        // Never substitute compiled payload capabilities for a resident
        // endpoint whose fresh status disappeared or became incompatible.
        support.retain(|(b, _)| *b != backend);
        if let Ok(status) = crate::activation::read_status(&env.ctl)
            && let Some(evidence) = resident_support(status, backend, 65536)
        {
            support.push((backend, evidence));
        }
    }
    if facts.kpm == KpmFact::Live {
        support.retain(|(b, _)| *b != NativeBackend::Kpm);
        if let Some(evidence) = client
            .and_then(|c| c.status().ok().flatten())
            .and_then(|status| {
                resident_support(
                    status,
                    NativeBackend::Kpm,
                    (vpnhide_protocol::KPM_ARGS_LEN - 1) as u32,
                )
            })
        {
            support.push((NativeBackend::Kpm, evidence));
        }
    }
    (capabilities, support)
}

fn project_policies(
    config: &CanonicalConfig,
    packages: &PackageUidMap,
) -> Vec<(NativeBackend, crate::payloads::projection::Projection)> {
    let inputs = crate::runtime::ProjectionInputs::new(config);
    [
        NativeBackend::Builtin,
        NativeBackend::Kmod,
        NativeBackend::Kpm,
        NativeBackend::Zygisk,
    ]
    .into_iter()
    .filter_map(|backend| {
        crate::payloads::projection::project(&inputs, backend, packages)
            .ok()
            .map(|p| (backend, p))
    })
    .collect()
}

/// Read-only future-family applicability, using the same observations and full
/// projections as boot preparation. This is not a load or a publication permit.
pub(crate) fn preview_choice(
    env: &NativeEnv,
    config: &CanonicalConfig,
    packages: &PackageUidMap,
) -> Result<ChoicePreview, PreparationFailure> {
    preview_choice_kind(env, config, packages, false, None)
}

/// Next-boot publication applicability. Current provider mapping is only a
/// prerequisite to staging, never recipient consumption or hook coverage.
pub(crate) fn preview_projection_choice(
    env: &NativeEnv,
    config: &CanonicalConfig,
    packages: &PackageUidMap,
) -> Result<ChoicePreview, PreparationFailure> {
    preview_choice_kind(env, config, packages, true, None)
}
pub(crate) fn preview_projection_adoption_choice(
    env: &NativeEnv,
    config: &CanonicalConfig,
    packages: &PackageUidMap,
    root: &Path,
    legacy: &crate::maintenance::legacy_modules::LegacyInventory,
) -> Result<ChoicePreview, PreparationFailure> {
    if env.modules.as_ref() != Some(&root.join("data/adb/modules"))
        || env.module_dir(NativeBackend::Zygisk)
            != Some(root.join("data/adb/modules/vpnhide_zygisk"))
    {
        return Err("legacy adoption namespace changed".into());
    }
    preview_choice_kind(env, config, packages, true, Some((root, legacy)))
}
fn preview_choice_kind(
    env: &NativeEnv,
    config: &CanonicalConfig,
    packages: &PackageUidMap,
    publication: bool,
    legacy: Option<(&Path, &crate::maintenance::legacy_modules::LegacyInventory)>,
) -> Result<ChoicePreview, PreparationFailure> {
    let boot_id = read_boot_id(&env.boot_id_path);
    if boot_id.is_empty() || boot_id.len() > 128 {
        return Err("backend_choice_boot_identity_unavailable".into());
    }
    let root = active_root(env)?.ok_or("backend_choice_requires_managed_core_bundle")?;
    let catalog = verified_catalog(&root)?;
    catalog
        .manifest
        .require_complete()
        .map_err(|e| e.to_string())?;
    let probe = probe_kpm(env.kpm_lock.as_deref());
    let mut facts = gather(env, probe.fact);
    let zygisk = if publication {
        crate::payloads::device::zygisk_loader(Path::new("/proc"))
    } else {
        zygisk_recipient(env, &catalog)
    };
    let (mut capabilities, support) = observe_support(env, &facts, probe.client.as_ref(), zygisk);
    let ownership = if let Some((root, legacy)) = legacy {
        // Model the next boot only. The actual scan must still refuse to
        // load beside an old module until the manager has retired it.
        use crate::maintenance::legacy_modules::Standalone;
        legacy.require_unchanged(root).map_err(|e| e.to_string())?;
        let known = legacy
            .standalone()
            .ok_or("ambiguous standalone installation")?;
        if managed_projection_may_exist(env) || !facts.staged.is_empty() {
            return Err("pending or independent runtime".into());
        }
        facts
            .installed
            .retain(|backend| known != Standalone::Native(*backend));
        crate::payloads::device::resident_ownership(&facts, false)
    } else {
        capabilities.ownership
    };
    // Only a read-only next-boot applicability preview. The caller retains and
    // checks actual ownership separately; this never enters a load executor.
    capabilities.ownership = selection::Ownership::Clear;
    let projections = project_policies(config, packages);
    let requirements: Vec<_> = projections
        .iter()
        .map(|(b, p)| (*b, p.requirements))
        .collect();
    let assessment =
        selection::assess_projected(&catalog.manifest, &capabilities, &requirements, &support)
            .map_err(|e| e.to_string())?;
    if read_boot_id(&env.boot_id_path) != boot_id {
        return Err("backend_choice_boot_changed_during_preparation".into());
    }
    Ok(ChoicePreview {
        assessment,
        ownership,
        boot_id,
        binding: BundleIdentity {
            root,
            manifest_sha256: manifest_digest(&catalog.manifest),
            manifest_file_sha256: Some(catalog.manifest_sha256),
            source_commit: catalog.manifest.bundle_commit,
            root_identity: Some(catalog.root_identity),
            wire: String::new(),
            zygisk_recipient: None,
        },
    })
}

impl Prepared {
    pub(super) fn from_bundle(
        env: NativeEnv,
        filesystem_hiding: bool,
        facts: ScanFacts,
        client: Option<CoreKpm>,
        root: PathBuf,
        config: &CanonicalConfig,
        packages: Option<PackageUidMap>,
    ) -> Result<Self, PreparationFailure> {
        let catalog = verified_catalog(&root)?;
        catalog
            .manifest
            .require_complete()
            .map_err(|e| e.to_string())?;
        // The first selection consumes the complete observation that ended
        // boot readiness. Recovery and fallback require their own fresh read.
        let packages = match packages {
            Some(packages) => packages,
            None => PackageUidMap::from_pm()
                .map_err(|e| format!("package inventory unavailable: {e}"))?,
        };
        let (capabilities, support) = observe_support(
            &env,
            &facts,
            client.as_ref(),
            zygisk_recipient(&env, &catalog),
        );
        Self::bind_bundle(
            env,
            filesystem_hiding,
            facts,
            client,
            root,
            catalog,
            config,
            &packages,
            &capabilities,
            &support,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_bundle(
        env: NativeEnv,
        filesystem_hiding: bool,
        facts: ScanFacts,
        client: Option<CoreKpm>,
        root: PathBuf,
        catalog: Catalog,
        config: &CanonicalConfig,
        packages: &PackageUidMap,
        capabilities: &Capabilities,
        support: &[(NativeBackend, Support)],
    ) -> Result<Self, PreparationFailure> {
        let projections = project_policies(config, packages);
        let requirements: Vec<(NativeBackend, Policy)> = projections
            .iter()
            .map(|(b, p)| (*b, p.requirements))
            .collect();
        let assessment = selection::assess_choice(
            &catalog.manifest,
            capabilities,
            &requirements,
            support,
            env.backend_choice,
            env.previous_kernel,
        )
        .map_err(|e| e.to_string())?;
        let evidence = selection_evidence::capture(&env, &catalog, capabilities, &assessment)?;
        let result = (|| -> Result<Self, String> {
            let (backend, resident) = match assessment.decision {
                Decision::Select(b) => (b, false),
                Decision::ReconcileResident(b)
                    if crate::payloads::device::resident_eligible(&assessment, b) =>
                {
                    (b, true)
                }
                _ => {
                    return Err(format!(
                        "bundled selection held: {:?}; candidates={:?}",
                        assessment.decision, assessment.candidates
                    ));
                }
            };
            Self::freeze_candidate(
                env,
                filesystem_hiding,
                facts,
                client,
                root,
                &catalog,
                &assessment,
                &projections,
                backend,
                resident,
            )
        })();
        match result {
            Ok(mut prepared) => {
                prepared.intent.selection_evidence = Some(evidence);
                Ok(prepared)
            }
            Err(reason) => Err(PreparationFailure {
                reason,
                evidence: Some(Box::new(evidence)),
            }),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn freeze_candidate(
        mut env: NativeEnv,
        filesystem_hiding: bool,
        facts: ScanFacts,
        client: Option<CoreKpm>,
        root: PathBuf,
        catalog: &Catalog,
        assessment: &selection::Assessment,
        projections: &[(NativeBackend, crate::payloads::projection::Projection)],
        backend: NativeBackend,
        resident: bool,
    ) -> Result<Self, String> {
        let projected = projections
            .iter()
            .find(|(b, _)| *b == backend)
            .ok_or("selected projection missing")?
            .1
            .clone();
        let candidate = assessment
            .candidates
            .iter()
            .find(|c| c.backend == backend)
            .ok_or("selected candidate missing")?;
        let plan = Plan::for_candidate(backend, resident);
        let expected = if matches!(plan, Plan::Load(_)) {
            let index = *candidate
                .payload_indices
                .first()
                .ok_or("selected payload missing")?;
            let metadata = &catalog.payloads[index].metadata;
            env.payload_override = Some(
                root.join(
                    metadata
                        .implementation
                        .relative_path()
                        .map_err(|e| e.to_string())?,
                ),
            );
            Some(metadata.clone())
        } else {
            None
        };
        let zygisk_recipient = if backend == NativeBackend::Zygisk {
            let recipient = env
                .zygisk_installation
                .as_ref()
                .ok_or("Zygisk installation unavailable")?
                .verified_recipient(catalog)
                .map_err(|e| e.to_string())?;
            env.zygisk_module = Some(
                recipient
                    .as_ref()
                    .map_or_else(|| root.clone(), |r| r.path.clone()),
            );
            recipient
        } else {
            None
        };
        let mut prepared = Self::from_plan(env, filesystem_hiding, facts, client, plan)?;
        if let Some(expected) = expected {
            let copied = prepared
                .intent
                .payload
                .as_ref()
                .ok_or("verified payload vanished before preparation")?;
            if copied.sha256 != expected.sha256 || copied.bytes != expected.bytes {
                return Err(
                    "payload changed after catalog verification; no effect dispatched".into(),
                );
            }
            prepared
                .intent
                .payload
                .as_mut()
                .expect("verified payload")
                .init_contract = expected.init_contract;
        }
        prepared.intent.bundle = Some(BundleIdentity {
            root,
            root_identity: Some(catalog.root_identity),
            manifest_sha256: manifest_digest(&catalog.manifest),
            manifest_file_sha256: Some(catalog.manifest_sha256.clone()),
            source_commit: catalog.manifest.bundle_commit.clone(),
            wire: projected.wire,
            zygisk_recipient,
        });
        prepared.env.bundle_identity = prepared.intent.bundle.clone();
        Ok(prepared)
    }
}

pub(super) fn validate_binding(binding: Option<&BundleIdentity>) -> Result<(), String> {
    validate_binding_owned(binding, 0)
}
pub(crate) fn validate_binding_owned(
    binding: Option<&BundleIdentity>,
    uid: u32,
) -> Result<(), String> {
    let Some(binding) = binding else {
        return Ok(());
    };
    if !binding.valid_recipient() {
        return Err("prepared recipient is outside the frozen source namespace".into());
    }
    let catalog = verified_catalog(&binding.root)?;
    if binding
        .root_identity
        .is_some_and(|id| id != catalog.root_identity)
        || manifest_digest(&catalog.manifest) != binding.manifest_sha256
        || binding
            .manifest_file_sha256
            .as_ref()
            .is_some_and(|sha| sha != &catalog.manifest_sha256)
        || catalog.manifest.bundle_commit != binding.source_commit
    {
        return Err("prepared bundle generation changed; no effect dispatched".into());
    }
    if let Some(recipient) = &binding.zygisk_recipient {
        let actual = crate::maintenance::zygisk_projection::ProjectionImage::inspect_code_owned(
            &recipient.path,
            &recipient.image.descriptor,
            uid,
        )
        .map_err(|e| e.to_string())?;
        if actual != recipient.image {
            return Err("prepared managed recipient generation changed".into());
        }
    }
    Ok(())
}

fn compiled(hooks: u32, wire_capacity: u32, default_mask: bool) -> Support {
    Support {
        hooks,
        target_capacity: vpnhide_protocol::MAX_TARGET_UIDS as u32,
        wire_capacity,
        default_mask,
    }
}

fn resident_support(
    status: vpnhide_protocol::Status,
    backend: NativeBackend,
    wire_capacity: u32,
) -> Option<Support> {
    let expected = match backend {
        NativeBackend::Builtin => Backend::Builtin,
        NativeBackend::Kmod => Backend::Kmod,
        NativeBackend::Kpm => Backend::Kpm,
        NativeBackend::Zygisk => return None,
    };
    // Admission compares policy coverage, not just installed hook bits.
    (status.backend == expected as u32 && status.allows_configuration()).then(|| {
        compiled(
            status.hooks | backend.kernel_gated_hooks(status.kver),
            wire_capacity,
            true,
        )
    })
}

/// Rebind only the same active generation. A staged/replaced bundle cannot change
/// the recipient or pretend it is the payload retained by an earlier startup.
pub fn restore_environment(
    env: NativeEnv,
    intent: Option<&TransitionIntent>,
) -> Result<NativeEnv, String> {
    restore_environment_owned(env, intent, 0)
}
fn restore_environment_owned(
    mut env: NativeEnv,
    intent: Option<&TransitionIntent>,
    uid: u32,
) -> Result<NativeEnv, String> {
    let active = active_root(&env)?;
    let Some(binding) = intent.and_then(|i| i.bundle.as_ref()) else {
        if active.is_some() {
            return Err(
                "active bundle has no matching durable generation; explicit recovery required"
                    .into(),
            );
        }
        return Ok(env);
    };
    if active.as_ref() != Some(&binding.root) {
        return Err("active bundle root changed".into());
    }
    validate_binding_owned(Some(binding), uid)?;
    let catalog = verified_catalog(&binding.root)?;
    catalog
        .manifest
        .require_complete()
        .map_err(|e| e.to_string())?;
    if binding
        .root_identity
        .is_some_and(|id| id != catalog.root_identity)
        || manifest_digest(&catalog.manifest) != binding.manifest_sha256
        || catalog.manifest.bundle_commit != binding.source_commit
    {
        return Err("active bundle generation changed in this boot; no startup replayed".into());
    }
    env.bundle_identity = Some(binding.clone());
    let intent = intent.expect("binding came from intent");
    if let Some(payload) = &intent.payload {
        let matches = catalog.payloads.iter().any(|p| {
            p.metadata.sha256 == payload.sha256
                && p.metadata.bytes == payload.bytes
                && p.metadata
                    .implementation
                    .relative_path()
                    .is_ok_and(|path| binding.root.join(path) == payload.source)
        });
        if !matches {
            return Err("prepared payload is not a member of the active catalog".into());
        }
        env.payload_override = Some(payload.source.clone());
    }
    if intent.action == TransitionAction::Adopt(NativeBackend::Zygisk) {
        env.zygisk_module = Some(binding.recipient().0.to_owned());
    }
    Ok(env)
}

fn verified_catalog(root: &Path) -> Result<Catalog, String> {
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW)
        .open(root)
        .map_err(|e| e.to_string())?;
    let mut prop = String::new();
    crate::payloads::open_beneath(&directory, "module.prop")
        .map_err(|e| e.to_string())?
        .take(8193)
        .read_to_string(&mut prop)
        .map_err(|e| e.to_string())?;
    let ids: Vec<_> = prop
        .lines()
        .filter_map(|line| line.strip_prefix("id="))
        .collect();
    if prop.len() > 8192
        || ids != ["vpnhide_core"]
        || root.join("disable").exists()
        || root.join("remove").exists()
    {
        return Err("active Core module identity/eligibility invalid".into());
    }
    let catalog = Catalog::open_pinned(&directory).map_err(|e| format!("active catalog: {e}"))?;
    catalog
        .require_gki_versions(None)
        .map_err(|e| format!("active GKI payload: {e}"))?;
    use std::os::unix::fs::MetadataExt;
    let current = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW)
        .open(root)
        .map_err(|e| e.to_string())?
        .metadata()
        .map_err(|e| e.to_string())?;
    if (current.dev(), current.ino()) != catalog.root_identity {
        return Err("active bundle directory changed".into());
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payloads::{Abi, KMIS, Payload, PayloadKind, selection::Ownership};
    use std::io::{Seek, SeekFrom};
    use vpnhide_core_rpc::{AppConfig, NativeRole};

    #[test]
    fn managed_policy_recipient_is_frozen_independently_of_catalog_and_never_rediscovered() {
        let (_root, env) = crate::maintenance::zygisk_projection::tests::active_binding_fixture();
        let binding = env.bundle_identity.as_ref().unwrap();
        let uid = unsafe { libc::geteuid() };
        validate_binding_owned(Some(binding), uid).unwrap();
        let intent = TransitionIntent {
            selection_evidence: None,
            boot_id: "boot".into(),
            filesystem_hiding: false,
            action: TransitionAction::Adopt(NativeBackend::Zygisk),
            payload: None,
            bundle: Some(binding.clone()),
            retire_zygisk: None,
            retire_directory_identity: None,
        };
        let mut stale_env = env.clone();
        stale_env.zygisk_module = Some(binding.root.clone());
        let restored = restore_environment_owned(stale_env, Some(&intent), uid).unwrap();
        assert_eq!(
            restored.zygisk_module.as_deref(),
            Some(binding.recipient().0)
        );
        assert_ne!(binding.recipient().0, binding.root);
        assert_eq!(binding.recipient().0, env.zygisk_module.as_deref().unwrap());
        let manifest_path = binding.root.join("payloads/manifest.json");
        let raw = fs::read(&manifest_path).unwrap();
        let mut changed = raw.clone();
        changed.extend_from_slice(b"\n ");
        fs::write(&manifest_path, changed).unwrap();
        assert!(restore_environment_owned(env.clone(), Some(&intent), uid).is_err());
        fs::write(&manifest_path, raw).unwrap();
        for variant in 0..4 {
            let mut wrong = binding.clone();
            match variant {
                0 => wrong.zygisk_recipient.as_mut().unwrap().path = binding.root.clone(),
                1 => wrong.zygisk_recipient.as_mut().unwrap().image.directory.1 += 1,
                2 => wrong.manifest_file_sha256 = Some("f".repeat(64)),
                _ => {
                    wrong.zygisk_recipient.as_mut().unwrap().image.files.clear();
                }
            }
            assert!(validate_binding_owned(Some(&wrong), uid).is_err());
        }
        // Replacing a directory with identical code bytes is a different recipient.
        let recipient = binding.zygisk_recipient.as_ref().unwrap();
        let old = recipient.path.with_extension("old");
        fs::rename(&recipient.path, &old).unwrap();
        fs::create_dir_all(recipient.path.join("zygisk")).unwrap();
        for name in [
            "module.prop",
            "vpnhide-projection.json",
            "zygisk/arm64-v8a.so",
            "zygisk/armeabi-v7a.so",
        ] {
            fs::copy(old.join(name), recipient.path.join(name)).unwrap();
        }
        assert!(validate_binding_owned(Some(binding), uid).is_err());
        assert!(restore_environment_owned(env.clone(), Some(&intent), uid).is_err());
        assert!(
            env.zygisk_installation
                .as_ref()
                .unwrap()
                .verified_recipient(&Catalog::open(&binding.root).unwrap())
                .is_err()
        );
    }

    #[test]
    fn prepared_managed_policy_binds_the_configured_recipient_instead_of_core_directory() {
        let (_root, mut env) =
            crate::maintenance::zygisk_projection::tests::active_binding_fixture();
        let (_unused, _, _, config, packages, mut capabilities) = fixture();
        capabilities.zygisk = Runtime::Ready;
        let mut support = support();
        support.push((
            NativeBackend::Zygisk,
            compiled(ZYGISK_HOOK_MASK, 65536, false),
        ));
        env.backend_choice = vpnhide_core_rpc::BackendChoice::Fixed {
            backend: NativeBackend::Zygisk,
        };
        let root = env.bundle_identity.as_ref().unwrap().root.clone();
        let prepared = Prepared::bind_bundle(
            env,
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &capabilities,
            &support,
        )
        .unwrap();
        assert_eq!(prepared.selected(), Some(NativeBackend::Zygisk));
        let binding = prepared.intent.bundle.as_ref().unwrap();
        assert!(binding.zygisk_recipient.is_some());
        assert_eq!(
            prepared.environment().zygisk_module.as_deref(),
            Some(binding.recipient().0)
        );
        assert_ne!(binding.recipient().0, root);
        validate_binding_owned(Some(binding), unsafe { libc::geteuid() }).unwrap();
        // Same-boot recovery revalidates the loader against the full catalog.
        let environment = prepared.environment();
        let catalog_root = environment
            .zygisk_catalog_root(binding.recipient().0)
            .unwrap();
        assert_eq!(catalog_root, root);
        assert_eq!(
            Catalog::open(catalog_root).unwrap().manifest_sha256,
            binding.manifest_file_sha256.clone().unwrap()
        );
        assert!(environment.zygisk_catalog_root(&root).is_none());
        // The final inventory runs after preparation has selected the managed
        // policy directory. It must still look for independent installations.
        assert!(prepared.dispatch_ownership_clear());
        let modules = root.parent().unwrap();
        for id in ["vpnhide_zygisk", "vpnhide_kmod", "vpnhide_kpm"] {
            let legacy = modules.join(id);
            fs::create_dir(&legacy).unwrap();
            fs::write(legacy.join("module.prop"), format!("id={id}\n")).unwrap();
            assert!(!prepared.dispatch_ownership_clear(), "{id}");
            fs::remove_file(legacy.join("module.prop")).unwrap();
            fs::remove_dir(&legacy).unwrap();
        }
        assert!(prepared.dispatch_ownership_clear());
        assert!(
            !binding
                .recipient()
                .0
                .join(vpnhide_protocol::zygisk_activation::FILE_NAME)
                .exists()
        );
    }

    #[test]
    fn recipient_journal18_recovery_preserves_old_holds_and_rejects_older_schema_or_wrong_family() {
        let (root, env) = crate::maintenance::zygisk_projection::tests::active_binding_fixture();
        let binding = env.bundle_identity.unwrap();
        let intent = TransitionIntent {
            selection_evidence: None,
            boot_id: "boot".into(),
            filesystem_hiding: false,
            action: TransitionAction::Adopt(NativeBackend::Zygisk),
            payload: None,
            bundle: Some(binding),
            retire_zygisk: None,
            retire_directory_identity: None,
        };
        let mut journal = crate::journal::Journal {
            issued_through: 19,
            expired_through: 3,
            expired_holds: vec![
                vpnhide_core_rpc::ConfigPhase::Native,
                vpnhide_core_rpc::ConfigPhase::Ports,
            ],
            native_startup: Some(crate::journal::NativeStartup {
                boot_id: "boot".into(),
                config_revision: 8,
                filesystem_hiding: false,
                intent: Some(intent),
                repair_op: None,
                completed: None,
            }),
            ..crate::journal::read(&root.path().join("persistent/journal.json")).unwrap()
        };
        let path = root.path().join("test-journal.json");
        crate::journal::write_atomic(&path, &journal).unwrap();
        let recovered = crate::journal::read(&path).unwrap();
        assert_eq!(recovered.native_startup, journal.native_startup);
        assert_eq!(recovered.expired_holds, journal.expired_holds);
        assert_eq!(recovered.issued_through, 19);
        assert_eq!(recovered.expired_through, 3);
        assert!(recovered.zygisk_exposed_in("boot"));
        let mut unowned = journal.clone();
        unowned.zygisk_projection = None;
        crate::journal::write_atomic(&path, &unowned).unwrap();
        assert!(crate::journal::read(&path).is_err());
        let mut historical = unowned.clone();
        historical
            .native_attempts
            .push(crate::journal::NativeAttemptHistory {
                attempt: historical.native_startup.take().unwrap(),
                superseded_by: None,
            });
        crate::journal::write_atomic(&path, &historical).unwrap();
        let recovered = crate::journal::read(&path).unwrap();
        assert_eq!(recovered.native_attempts, historical.native_attempts);
        assert_eq!(recovered.expired_holds, historical.expired_holds);
        let recipient = historical.native_attempts[0]
            .attempt
            .intent
            .as_mut()
            .unwrap()
            .bundle
            .as_mut()
            .unwrap()
            .zygisk_recipient
            .as_mut()
            .unwrap();
        recipient.image.descriptor.operation = 20;
        crate::journal::write_atomic(&path, &historical).unwrap();
        assert!(crate::journal::read(&path).is_err());
        // The pre-23 backend choice carried a mandatory edit marker.
        let op = journal.backend_choice.as_ref().unwrap().operation;
        journal.get_mut(op).unwrap().legacy_edit =
            Some(vpnhide_core_rpc::ConfigEdit::RepairActivation.into());
        journal.version = 17;
        crate::journal::write_atomic(&path, &journal).unwrap();
        assert!(crate::journal::read(&path).is_err());
        let mut legacy = journal.clone();
        legacy
            .native_startup
            .as_mut()
            .unwrap()
            .intent
            .as_mut()
            .unwrap()
            .bundle
            .as_mut()
            .unwrap()
            .zygisk_recipient = None;
        crate::journal::write_atomic(&path, &legacy).unwrap();
        let migrated = crate::journal::read(&path).unwrap();
        assert_eq!(migrated.version, vpnhide_build_contract::JOURNAL_VERSION);
        assert_eq!(migrated.expired_holds, legacy.expired_holds);
        assert_eq!(migrated.native_startup, legacy.native_startup);
        journal.version = vpnhide_build_contract::JOURNAL_VERSION;
        journal
            .native_startup
            .as_mut()
            .unwrap()
            .intent
            .as_mut()
            .unwrap()
            .action = TransitionAction::Adopt(NativeBackend::Builtin);
        crate::journal::write_atomic(&path, &journal).unwrap();
        assert!(crate::journal::read(&path).is_err());
    }

    #[test]
    fn refusal_retains_kmi_inputs_and_exact_manifest_replacement_blocks_dispatch() {
        let (_temp, env, root, config, packages, mut caps) = fixture();
        caps.kernel_release = "5.15.123-custom".into();
        let failure = Prepared::bind_bundle(
            env.clone(),
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &support(),
        )
        .err()
        .unwrap();
        assert!(failure.no_eligible_auto_backend(vpnhide_core_rpc::BackendChoice::Auto));
        assert!(
            !failure.no_eligible_auto_backend(vpnhide_core_rpc::BackendChoice::Fixed {
                backend: NativeBackend::Kmod,
            })
        );
        let mut invalid = failure.clone();
        invalid.evidence.as_mut().unwrap().boot_id.clear();
        assert!(!invalid.no_eligible_auto_backend(vpnhide_core_rpc::BackendChoice::Auto));
        let mut held = failure.clone();
        held.evidence.as_mut().unwrap().decision =
            vpnhide_core_rpc::NativeSelectionDecision::BlockedOwnership;
        assert!(!held.no_eligible_auto_backend(vpnhide_core_rpc::BackendChoice::Auto));
        let evidence = failure.evidence.unwrap();
        assert!(evidence.valid());
        assert_eq!(evidence.candidate_kmis.len(), 2);
        assert_eq!(
            evidence.decision,
            vpnhide_core_rpc::NativeSelectionDecision::NoEligibleCandidate
        );
        assert!(!env.state_file.exists());
        caps.kernel_release = "6.1.157-android14".into();
        let prepared = Prepared::bind_bundle(
            env,
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &support(),
        )
        .unwrap();
        assert!(prepared.validate_binding().is_ok());
        let path = root.join("payloads/manifest.json");
        let mut raw = fs::read(&path).unwrap();
        assert_eq!(
            prepared
                .intent
                .selection_evidence
                .as_ref()
                .unwrap()
                .manifest_file_sha256,
            hex::encode(Sha256::digest(&raw))
        );
        raw.extend_from_slice(b"\n ");
        fs::write(path, raw).unwrap();
        assert!(prepared.validate_binding().is_err());
    }

    #[test]
    fn legacy_kpm_admits_bind_without_claiming_other_missing_hooks() {
        let bind = Hook::SocketBindInterface.bit();
        let support = |kver| {
            resident_support(
                vpnhide_protocol::Status {
                    backend: Backend::Kpm as u32,
                    kver,
                    hooks: 0x3ff,
                    error: 0,
                },
                NativeBackend::Kpm,
                1023,
            )
            .unwrap()
            .hooks
        };
        assert_eq!(support(0x413ff), 0x3ff | bind);
        assert_eq!(support(0x50300), 0x3ff);
        assert_eq!(support(0), 0x3ff);
        assert_eq!(NativeBackend::Kmod.kernel_gated_hooks(0x413ff), 0);
    }

    #[test]
    fn resident_status_cannot_borrow_another_backend_or_compiled_capabilities() {
        let status = vpnhide_protocol::Status {
            backend: Backend::Kmod as u32,
            kver: 0x60100,
            hooks: KERNEL_HOOK_MASK,
            error: 0,
        };
        assert!(resident_support(status, NativeBackend::Kmod, 65536).is_some());
        for backend in [
            NativeBackend::Builtin,
            NativeBackend::Kpm,
            NativeBackend::Zygisk,
        ] {
            assert!(resident_support(status, backend, 65536).is_none());
        }
        let (_temp, env, root, config, packages, mut caps) = fixture();
        caps.ownership = Ownership::Resident(NativeBackend::Kmod);
        let mut facts = facts();
        facts.kernel = KernelFact::Kmod;
        let prepared = Prepared::bind_bundle(
            env,
            false,
            facts,
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &[],
        );
        let failure = prepared
            .err()
            .expect("fresh resident evidence is mandatory");
        assert!(failure.reason.contains("CoverageUnknown"));
        assert_eq!(
            failure.evidence.unwrap().decision,
            vpnhide_core_rpc::NativeSelectionDecision::ReconcileResident {
                backend: NativeBackend::Kmod,
            }
        );
    }

    #[test]
    fn resident_builtin_wins_without_rewriting_a_manual_kernel_preference() {
        use vpnhide_core_rpc::BackendChoice;
        for backend in [NativeBackend::Kmod, NativeBackend::Kpm] {
            let (_temp, mut env, root, config, packages, mut caps) = fixture();
            let saved = BackendChoice::Fixed { backend };
            env.backend_choice = saved;
            caps.ownership = Ownership::Resident(NativeBackend::Builtin);
            caps.builtin = Runtime::Ready;
            let mut facts = facts();
            facts.kernel = KernelFact::Builtin;
            let bind = |support: &[(NativeBackend, Support)]| {
                Prepared::bind_bundle(
                    env.clone(),
                    false,
                    facts.clone(),
                    None,
                    root.clone(),
                    verified_catalog(&root).unwrap(),
                    &config,
                    &packages,
                    &caps,
                    support,
                )
            };
            let prepared = bind(&[(
                NativeBackend::Builtin,
                compiled(KERNEL_HOOK_MASK, 1023, true),
            )])
            .unwrap();
            assert_eq!(
                prepared.intent.action,
                TransitionAction::Adopt(NativeBackend::Builtin)
            );
            assert!(prepared.intent.payload.is_none());
            assert_eq!(prepared.env.backend_choice, saved);

            // The matching kmod payload must not be loaded alongside unverified Builtin.
            let error = bind(&support())
                .err()
                .expect("unverified Builtin cannot be replaced");
            assert!(error.reason.contains("CoverageUnknown"), "{}", error.reason);
        }
    }

    #[test]
    fn partial_resident_retains_observed_hooks_without_relaxing_required_coverage() {
        for backend in [
            NativeBackend::Builtin,
            NativeBackend::Kmod,
            NativeBackend::Kpm,
        ] {
            for (error, hooks, allowed) in [
                (4, Hook::DevIoctl.bit(), true),
                (4, 0, false),
                (0, Hook::DevIoctl.bit(), true),
                (1, KERNEL_HOOK_MASK, false),
                (2, KERNEL_HOOK_MASK, false),
                (3, KERNEL_HOOK_MASK, false),
                (99, KERNEL_HOOK_MASK, false),
            ] {
                let (_temp, env, root, config, packages, mut caps) = fixture();
                caps.ownership = Ownership::Resident(backend);
                caps.builtin = if backend == NativeBackend::Builtin {
                    Runtime::Ready
                } else {
                    Runtime::Absent
                };
                // These facts forbid a fresh load but must not replace a
                // positively observed compatible resident implementation.
                caps.kernel_release = "vendor-custom-without-gki-evidence".into();
                caps.kernel_machine.clear();
                caps.module_loading = Runtime::Unsupported;
                caps.kpm = Runtime::Unsupported;
                let mut facts = facts();
                facts.kernel = match backend {
                    NativeBackend::Builtin => KernelFact::Builtin,
                    NativeBackend::Kmod => KernelFact::Kmod,
                    _ => KernelFact::Absent,
                };
                if backend == NativeBackend::Kpm {
                    facts.kpm = KpmFact::Live;
                }
                let support: Vec<_> = resident_support(
                    vpnhide_protocol::Status {
                        backend: match backend {
                            NativeBackend::Builtin => Backend::Builtin as u32,
                            NativeBackend::Kmod => Backend::Kmod as u32,
                            NativeBackend::Kpm => Backend::Kpm as u32,
                            NativeBackend::Zygisk => unreachable!(),
                        },
                        kver: 0x60100,
                        hooks,
                        error,
                    },
                    backend,
                    1023,
                )
                .map(|support| {
                    assert_eq!(support.hooks, hooks);
                    (backend, support)
                })
                .into_iter()
                .collect();
                let prepared = Prepared::bind_bundle(
                    env,
                    false,
                    facts,
                    None,
                    root.clone(),
                    verified_catalog(&root).unwrap(),
                    &config,
                    &packages,
                    &caps,
                    &support,
                );
                assert_eq!(
                    prepared.is_ok(),
                    allowed,
                    "{backend:?} error={error} hooks={hooks}"
                );
                if let Ok(prepared) = prepared {
                    assert_eq!(prepared.intent.action, TransitionAction::Adopt(backend));
                    assert!(prepared.intent.payload.is_none());
                }
            }
        }
    }

    #[test]
    fn production_catalog_rejects_hash_valid_gki_without_loader_crcs() {
        let (_temp, _env, root, _config, _packages, _capabilities) = fixture();
        assert!(verified_catalog(&root).is_ok());
        let manifest_path = root.join("payloads/manifest.json");
        let mut manifest: Manifest =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        let payload = &mut manifest.payloads[0];
        let bytes = vpnhide_artifact_model::fixtures::init_contract_payload(true);
        fs::write(
            root.join(payload.implementation.relative_path().unwrap()),
            &bytes,
        )
        .unwrap();
        payload.sha256 = hex::encode(Sha256::digest(&bytes));
        payload.bytes = bytes.len() as u64;
        fs::write(manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        // Historical readers still retain/fence these exact bytes. They cannot
        // become a production activation catalog, even without a capability claim.
        assert!(Catalog::open(&root).is_ok());
        assert!(verified_catalog(&root).unwrap_err().contains("CRCs"));
    }

    fn fixture() -> (
        tempfile::TempDir,
        NativeEnv,
        PathBuf,
        CanonicalConfig,
        PackageUidMap,
        Capabilities,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let modules = temp.path().join("modules");
        let root = modules.join("vpnhide_core");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("module.prop"), "id=vpnhide_core\n").unwrap();
        let kinds = KMIS
            .iter()
            .map(|kmi| PayloadKind::Kmod { kmi: (*kmi).into() })
            .chain([
                PayloadKind::Kpm,
                PayloadKind::Zygisk { abi: Abi::Arm64 },
                PayloadKind::Zygisk { abi: Abi::Arm32 },
            ]);
        let payloads = kinds
            .map(|kind| {
                let path = root.join(kind.relative_path().unwrap());
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let bytes = if matches!(kind, PayloadKind::Kmod { .. }) {
                    vpnhide_artifact_model::fixtures::gki_contract_payload(true)
                } else {
                    b"payload".to_vec()
                };
                fs::write(path, &bytes).unwrap();
                Payload {
                    implementation: kind,
                    version: "test".into(),
                    source_commit: "a".repeat(40),
                    sha256: hex::encode(Sha256::digest(&bytes)),
                    bytes: bytes.len() as u64,
                    control_version: 2,
                    preflight_protocol: None,
                    init_contract: None,
                }
            })
            .collect();
        let manifest = Manifest {
            schema: crate::payloads::MANIFEST_VERSION,
            bundle_commit: "b".repeat(40),
            payloads,
        };
        fs::write(
            root.join("payloads/manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let boot_id_path = temp.path().join("boot");
        fs::write(&boot_id_path, "boot-a").unwrap();
        let env = NativeEnv {
            ctl: temp.path().join("ctl"),
            modules: Some(modules),
            kpm_lock: None,
            zygisk_module: None,
            boot_id_path,
            state_file: temp.path().join("owner/native.json"),
            legacy_root: None,
            apatch_kpms: temp.path().join("kpms"),
            payload_override: None,
            bundle_identity: None,
            backend_choice: vpnhide_core_rpc::BackendChoice::Auto,
            previous_kernel: None,
            withdrawal: None,
            zygisk_installation: None,
        };
        let mut config = CanonicalConfig::default();
        config.apps.insert(
            "com.example".into(),
            AppConfig {
                native: NativeRole {
                    enabled: true,
                    kernel: Some(vec!["dev_ioctl".into()]),
                    zygisk: Some(vec!["zygisk_ioctl".into()]),
                },
                ..Default::default()
            },
        );
        let packages =
            vpnhide_activator::parse_pm_packages("package:com.example uid:10123,110123\n");
        let caps = Capabilities {
            module_evidence: Default::default(),
            kernel_machine: "aarch64".into(),
            abi: Abi::Arm64,
            kernel_release: "6.1.157-android14".into(),
            builtin: Runtime::Absent,
            module_loading: Runtime::Ready,
            kpm: Runtime::Absent,
            zygisk: Runtime::Unknown,
            needs_arm32_zygisk: true,
            ownership: Ownership::Clear,
        };
        (temp, env, root, config, packages, caps)
    }
    fn facts() -> ScanFacts {
        ScanFacts {
            installed: vec![],
            staged: vec![],
            kernel: KernelFact::Absent,
            kpm: KpmFact::NoRuntime,
            kpm_may_be_live: false,
            kpm_filesystem_hiding: None,
        }
    }
    fn support() -> Vec<(NativeBackend, Support)> {
        vec![(NativeBackend::Kmod, compiled(KERNEL_HOOK_MASK, 65536, true))]
    }

    #[test]
    fn auto_rechecks_previous_kernel_against_the_new_catalog_and_runtime() {
        use crate::journal::{self, Journal, NativeStartup, NativeStartupResult};
        use crate::native_boot::{NativeBoot, Selection, selected_outcome};
        use vpnhide_core_rpc::{BackendChoice, SelectionMode};
        let (temp, mut env, root, config, packages, mut caps) = fixture();
        let selection = Selection {
            backend: NativeBackend::Kpm,
            mode: SelectionMode::Loaded,
            filesystem_hiding: Some(false),
        };
        let mut status = NativeBoot::blocked(env.clone(), 1, "fixture".into()).status;
        status.outcome = selected_outcome(selection);
        let mut stored = Journal {
            native_startup: Some(NativeStartup {
                boot_id: status.boot_id.clone(),
                config_revision: 1,
                filesystem_hiding: false,
                intent: None,
                repair_op: None,
                completed: Some(NativeStartupResult {
                    status,
                    selection: Some(selection),
                    rejection: None,
                }),
            }),
            ..Default::default()
        };
        let path = temp.path().join("operations.json");
        journal::write_atomic(&path, &stored).unwrap();
        let saved = journal::read(&path).unwrap();
        assert_eq!(saved.previous_kernel("boot-a"), None);
        fs::write(&env.boot_id_path, "boot-b").unwrap();
        env.previous_kernel = saved.previous_kernel("boot-b");
        assert_eq!(env.previous_kernel, Some(LoadableKernelBackend::Kpm));
        stored.native_startup.as_mut().unwrap().completed = None;
        assert_eq!(stored.previous_kernel("boot-b"), None);

        let mut support = support();
        support.push((
            NativeBackend::Kpm,
            compiled(
                KERNEL_HOOK_MASK | KPM_HOOK_MASK,
                (vpnhide_protocol::KPM_ARGS_LEN - 1) as u32,
                true,
            ),
        ));
        let bind = |env: &NativeEnv, caps: &Capabilities| {
            Prepared::bind_bundle(
                env.clone(),
                false,
                facts(),
                None,
                root.clone(),
                verified_catalog(&root).unwrap(),
                &config,
                &packages,
                caps,
                &support,
            )
            .map(|p| p.intent.action)
        };
        caps.kpm = Runtime::Ready;
        assert_eq!(
            bind(&env, &caps).unwrap(),
            TransitionAction::Load(LoadableKernelBackend::Kpm)
        );
        env.backend_choice = BackendChoice::Fixed {
            backend: NativeBackend::Kmod,
        };
        assert_eq!(
            bind(&env, &caps).unwrap(),
            TransitionAction::Load(LoadableKernelBackend::Kmod)
        );
        env.backend_choice = BackendChoice::Auto;
        for unavailable in [
            Runtime::Absent,
            Runtime::AuthenticationRequired,
            Runtime::Unsupported,
            Runtime::Unknown,
        ] {
            caps.kpm = unavailable;
            assert_eq!(
                bind(&env, &caps).unwrap(),
                TransitionAction::Load(LoadableKernelBackend::Kmod)
            );
        }
        caps.module_loading = Runtime::Unsupported;
        assert!(bind(&env, &caps).is_err());
        env.previous_kernel = Some(LoadableKernelBackend::Kmod);
        caps.kpm = Runtime::Ready;
        assert_eq!(
            bind(&env, &caps).unwrap(),
            TransitionAction::Load(LoadableKernelBackend::Kpm)
        );
    }

    #[test]
    fn catalog_policy_and_exact_payload_are_frozen_together() {
        let (_temp, env, root, config, packages, caps) = fixture();
        let catalog = verified_catalog(&root).unwrap();
        let mut prepared = Prepared::bind_bundle(
            env.clone(),
            false,
            facts(),
            None,
            root.clone(),
            catalog,
            &config,
            &packages,
            &caps,
            &support(),
        )
        .unwrap();
        assert_eq!(prepared.selected(), Some(NativeBackend::Kmod));
        assert_eq!(
            prepared.intent.bundle.as_ref().unwrap().source_commit,
            "b".repeat(40)
        );
        let wire = prepared.projected_wire().unwrap();
        assert_eq!(
            vpnhide_protocol::parse_config(wire.as_bytes())
                .unwrap()
                .targets
                .iter()
                .map(|t| t.uid)
                .collect::<Vec<_>>(),
            vec![10123, 110123]
        );
        let source = prepared.intent.payload.as_ref().unwrap().source.clone();
        fs::write(&source, b"replacement").unwrap();
        let staged = prepared.staged.as_mut().unwrap();
        staged.seek(SeekFrom::Start(0)).unwrap();
        let mut bytes = Vec::new();
        staged.read_to_end(&mut bytes).unwrap();
        assert_eq!(
            bytes,
            vpnhide_artifact_model::fixtures::gki_contract_payload(true)
        );
        assert!(restore_environment(env, Some(&prepared.intent)).is_err());
    }

    #[test]
    fn mutation_between_verification_and_preparation_is_not_loaded() {
        let (_temp, env, root, config, packages, caps) = fixture();
        let catalog = verified_catalog(&root).unwrap();
        let chosen = catalog
            .manifest
            .payloads
            .iter()
            .find(|p| matches!(&p.implementation,PayloadKind::Kmod{kmi} if kmi=="android14-6.1"))
            .unwrap();
        fs::write(
            root.join(chosen.implementation.relative_path().unwrap()),
            b"changed",
        )
        .unwrap();
        let result = Prepared::bind_bundle(
            env,
            false,
            facts(),
            None,
            root,
            catalog,
            &config,
            &packages,
            &caps,
            &support(),
        );
        assert!(
            result
                .err()
                .unwrap()
                .reason
                .contains("changed after catalog verification")
        );
    }

    #[test]
    fn unknown_kmi_and_missing_policy_coverage_are_not_arbitrary_choices() {
        let (_temp, env, root, config, packages, mut caps) = fixture();
        caps.kernel_release.clear();
        assert!(
            Prepared::bind_bundle(
                env.clone(),
                false,
                facts(),
                None,
                root.clone(),
                verified_catalog(&root).unwrap(),
                &config,
                &packages,
                &caps,
                &support()
            )
            .is_err()
        );
        caps.kernel_release = "6.1.157-android14".into();
        assert!(
            Prepared::bind_bundle(
                env,
                false,
                facts(),
                None,
                root.clone(),
                verified_catalog(&root).unwrap(),
                &config,
                &packages,
                &caps,
                &[(NativeBackend::Kmod, compiled(0, 65536, true))]
            )
            .is_err()
        );
    }

    #[test]
    fn restore_requires_the_same_active_manifest_and_does_not_reselect() {
        let (_temp, env, root, config, packages, caps) = fixture();
        let prepared = Prepared::bind_bundle(
            env.clone(),
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &support(),
        )
        .unwrap();
        assert!(restore_environment(env.clone(), Some(&prepared.intent)).is_ok());
        assert!(restore_environment(env.clone(), None).is_err());
        fs::write(root.join("module.prop"), "id=other_module\n").unwrap();
        assert!(restore_environment(env.clone(), Some(&prepared.intent)).is_err());
        fs::write(root.join("module.prop"), "id=vpnhide_core\n").unwrap();
        fs::write(root.join("disable"), "").unwrap();
        assert!(restore_environment(env.clone(), Some(&prepared.intent)).is_err());
        fs::remove_file(root.join("disable")).unwrap();
        let mut manifest = verified_catalog(&root).unwrap().manifest;
        manifest.bundle_commit = "c".repeat(40);
        fs::write(
            root.join("payloads/manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert!(
            restore_environment(env, Some(&prepared.intent))
                .err()
                .unwrap()
                .contains("generation changed")
        );
    }
    struct Writer {
        journal: crate::journal::Journal,
        path: PathBuf,
        writes: usize,
        fail_at: usize,
        policies: Vec<(NativeBackend, String)>,
        appear_during_begin: Option<PathBuf>,
    }
    impl Writer {
        fn persist(&mut self) -> Result<(), vpnhide_core_rpc::PhaseOutcome> {
            self.writes += 1;
            if self.writes == self.fail_at {
                return Err(vpnhide_core_rpc::PhaseOutcome::Unknown);
            }
            crate::journal::write_atomic(&self.path, &self.journal).unwrap();
            Ok(())
        }
    }
    impl crate::native_boot::transition::AttemptWriter for Writer {
        fn journal(&self) -> &crate::journal::Journal {
            &self.journal
        }
        fn can_dispatch(&self) -> bool {
            true
        }
        fn retire(&mut self, _: &Prepared) -> Result<(), vpnhide_core_rpc::PhaseOutcome> {
            Ok(())
        }
        fn begin(&mut self, p: &Prepared) -> Result<(), vpnhide_core_rpc::PhaseOutcome> {
            self.policies.push((
                p.selected().unwrap(),
                p.projected_wire().unwrap().to_owned(),
            ));
            self.journal
                .replace_native_startup(crate::journal::NativeStartup {
                    boot_id: p.intent.boot_id.clone(),
                    config_revision: 1,
                    filesystem_hiding: false,
                    intent: Some(p.intent.clone()),
                    repair_op: None,
                    completed: None,
                });
            self.persist()?;
            if let Some(path) = self.appear_during_begin.take() {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, b"name=vpnhide").unwrap();
            }
            Ok(())
        }
        fn complete(
            &mut self,
            r: crate::journal::NativeStartupResult,
        ) -> Result<(), vpnhide_core_rpc::PhaseOutcome> {
            self.journal.complete_native_startup(r);
            self.persist()
        }
    }
    fn frozen_single() -> (tempfile::TempDir, Prepared) {
        let (temp, env, root, config, packages, mut caps) = fixture();
        caps.kpm = Runtime::Ready;
        let support = [
            (NativeBackend::Kmod, compiled(KERNEL_HOOK_MASK, 65536, true)),
            (NativeBackend::Kpm, compiled(KERNEL_HOOK_MASK, 65536, true)),
        ];
        let p = Prepared::bind_bundle(
            env,
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &support,
        )
        .unwrap();
        assert_eq!(p.selected(), Some(NativeBackend::Kmod));
        (temp, p)
    }
    fn rejected(p: Prepared, epoch: u64, proven: bool) -> PreparedExecution {
        let mut boot = NativeBoot::blocked(p.env.clone(), epoch, "test".into());
        boot.status.boot_id = p.intent.boot_id.clone();
        let backend = p.selected().unwrap();
        boot.status.outcome = vpnhide_core_rpc::NativeBootOutcome::LoadFailed {
            backend,
            exit: Some(127),
            stderr: "signature diagnostic text is not authority".into(),
            dmesg_tail: vec![],
            kprobes: None,
            kretprobes: None,
            signature_rejected: true,
        };
        let rejection = proven.then(|| super::super::super::evidence::RejectionProof {
            boot_id: p.intent.boot_id.clone(),
            payload: p.intent.payload.clone().unwrap(),
            manifest_sha256: p.intent.bundle.as_ref().unwrap().manifest_sha256.clone(),
            source_commit: p.intent.bundle.as_ref().unwrap().source_commit.clone(),
            ownership_checked_boot_ms: 1,
            cause: if backend == NativeBackend::Kmod {
                super::super::super::evidence::RejectionCause::KmodBeforeDispatch { code: 127 }
            } else {
                super::super::super::evidence::RejectionCause::KpmBeforeDispatch
            },
        });
        PreparedExecution { boot, rejection }
    }
    #[test]
    fn auto_fallback_requires_durable_refusal_and_stops_after_the_other_load() {
        use crate::native_boot::{
            LoadableKernelBackend::{Kmod, Kpm},
            Selection, selected_outcome,
            transition::activate_boot_with,
        };
        use vpnhide_core_rpc::{BackendChoice, SelectionMode};
        for (first, other) in [(Kmod, Kpm), (Kpm, Kmod)] {
            let (temp, env, root, config, packages, mut caps) = fixture();
            caps.kpm = Runtime::Ready;
            let support = [NativeBackend::Kmod, NativeBackend::Kpm]
                .map(|b| (b, compiled(KERNEL_HOOK_MASK, 65536, true)));
            let bind = |hint, manual| {
                let mut env = env.clone();
                env.previous_kernel = Some(hint);
                if manual {
                    env.backend_choice = BackendChoice::Fixed {
                        backend: hint.into(),
                    };
                }
                Prepared::bind_bundle(
                    env,
                    false,
                    facts(),
                    None,
                    root.clone(),
                    verified_catalog(&root).unwrap(),
                    &config,
                    &packages,
                    &caps,
                    &support,
                )
                .unwrap()
            };
            for case in [
                "success",
                "manual",
                "unknown",
                "second-refusal",
                "second-intent-write",
                "second-result-write",
                "quarantine",
                "boot-changed",
                "changed",
                "unavailable",
                "intent-write",
                "completion-write",
                "late-owner",
            ] {
                let path = temp.path().join(case);
                let mut writer = Writer {
                    journal: Default::default(),
                    path: path.clone(),
                    writes: 0,
                    fail_at: match case {
                        "intent-write" => 1,
                        "completion-write" => 2,
                        "second-intent-write" => 3,
                        "second-result-write" => 4,
                        _ => 0,
                    },
                    policies: vec![],
                    appear_during_begin: None,
                };
                if case == "quarantine" {
                    writer
                        .journal
                        .native_quarantine
                        .push(crate::journal::NativeQuarantine {
                            backend: other,
                            sha256: bind(other, false).intent.payload.unwrap().sha256,
                        });
                }
                let mut calls = Vec::new();
                let result = activate_boot_with(
                    bind(first, case == "manual"),
                    &mut writer,
                    1,
                    |candidate| {
                        assert_eq!(candidate, other);
                        assert!(!matches!(
                            case,
                            "manual" | "unknown" | "completion-write" | "intent-write"
                        ));
                        let saved = crate::journal::read(&path).unwrap();
                        assert!(saved.backend_rejected("boot-a", first));
                        if case == "unavailable" {
                            return None;
                        }
                        let mut next = bind(candidate, false);
                        if case == "boot-changed" {
                            next.intent.boot_id = "boot-b".into();
                        }
                        if case == "changed" {
                            next.intent.bundle.as_mut().unwrap().root_identity = Some((0, 1));
                        }
                        if case == "late-owner" {
                            fs::write(&env.ctl, b"foreign").unwrap();
                        }
                        Some(next)
                    },
                    |p, e| {
                        calls.push(p.selected().unwrap());
                        if calls.len() == 1 || case == "second-refusal" {
                            return rejected(p, e, case != "unknown");
                        }
                        let mut boot = NativeBoot::blocked(p.env, e, "fixture".into());
                        let selection = Selection {
                            backend: other.into(),
                            mode: SelectionMode::Loaded,
                            filesystem_hiding: Some(false),
                        };
                        boot.status.outcome = selected_outcome(selection);
                        boot.selection = Some(selection);
                        PreparedExecution {
                            boot,
                            rejection: None,
                        }
                    },
                );
                if case == "late-owner" {
                    fs::remove_file(&env.ctl).unwrap();
                }
                let expected: Vec<NativeBackend> = match case {
                    "success" | "second-refusal" | "second-result-write" => {
                        vec![first.into(), other.into()]
                    }
                    "intent-write" => vec![],
                    _ => vec![first.into()],
                };
                assert_eq!(calls, expected, "{case}");
                assert_eq!(
                    result.is_err(),
                    matches!(
                        case,
                        "intent-write"
                            | "completion-write"
                            | "late-owner"
                            | "second-intent-write"
                            | "second-result-write"
                    ),
                    "{case}"
                );
                if case == "success" {
                    assert_eq!(result.unwrap().selected(), Some(other.into()));
                    let restored = crate::journal::read(&path).unwrap();
                    assert_eq!(restored.previous_kernel("boot-b"), Some(other));
                    assert_eq!(
                        restored.native_load_budget.unwrap().attempted,
                        [first, other]
                    );
                } else if case == "second-refusal" {
                    assert!(writer.journal.backend_rejected("boot-a", other));
                    assert!(writer.journal.backend_rejected("boot-a", first));
                }
                if matches!(case, "manual" | "unknown") {
                    // A user can leave the failed fixed preference on the next
                    // boot. The quarantined bytes must not be dispatched again.
                    fs::write(&env.boot_id_path, "boot-b").unwrap();
                    for manual in [true, false] {
                        let mut dispatched = vec![];
                        let res = activate_boot_with(
                            bind(first, manual),
                            &mut writer,
                            2,
                            |candidate| {
                                assert!(!manual && case != "unknown");
                                assert_eq!(candidate, other);
                                Some(bind(candidate, false))
                            },
                            |p, epoch| {
                                dispatched.push(p.selected().unwrap());
                                rejected(p, epoch, true)
                            },
                        );
                        if !manual && case == "manual" {
                            assert_eq!(dispatched, [NativeBackend::from(other)]);
                            assert!(res.is_ok());
                        } else {
                            assert!(dispatched.is_empty());
                            assert!(res.is_err());
                        }
                    }
                    fs::write(&env.boot_id_path, "boot-a").unwrap();
                }
            }
        }
    }

    #[test]
    fn explicit_repair_never_dispatches_an_alternative_and_preserves_policy() {
        for fail_at in 0..=2 {
            let (temp, prepared) = frozen_single();
            let mut writer = Writer {
                journal: Default::default(),
                path: temp.path().join("journal"),
                writes: 0,
                fail_at,
                policies: vec![],
                appear_during_begin: None,
            };
            let mut effects = 0;
            let result = crate::native_boot::transition::activate_with(
                prepared,
                &mut writer,
                1,
                true,
                |p, e| {
                    effects += 1;
                    rejected(p, e, true)
                },
            );
            assert_eq!(effects, [1, 0, 1][fail_at]);
            assert_eq!(result.is_ok(), fail_at == 0);
            if fail_at == 0 {
                assert_eq!(writer.policies.len(), 1);
                let config =
                    vpnhide_protocol::parse_config(writer.policies[0].1.as_bytes()).unwrap();
                assert_eq!(
                    config.targets.iter().map(|t| t.uid).collect::<Vec<_>>(),
                    [10123, 110123]
                );
                assert!(
                    writer
                        .journal
                        .backend_rejected("boot-a", LoadableKernelBackend::Kmod)
                );
                assert!(
                    !writer
                        .journal
                        .backend_rejected("boot-a", LoadableKernelBackend::Kpm)
                );
                let restored = crate::journal::read(&writer.path).unwrap();
                assert!(restored.backend_rejected("boot-a", LoadableKernelBackend::Kmod));
            }
        }
    }
    #[test]
    fn ambiguous_failure_retains_hold_and_replaced_root_never_dispatches() {
        let (temp, prepared) = frozen_single();
        let mut writer = Writer {
            journal: Default::default(),
            path: temp.path().join("journal"),
            writes: 0,
            fail_at: 0,
            policies: vec![],
            appear_during_begin: None,
        };
        let mut effects = 0;
        let boot = crate::native_boot::transition::activate_with(
            prepared,
            &mut writer,
            1,
            true,
            |p, e| {
                effects += 1;
                rejected(p, e, false)
            },
        )
        .unwrap();
        assert!(matches!(
            boot.status.outcome,
            vpnhide_core_rpc::NativeBootOutcome::LoadFailed { .. }
        ));
        assert_eq!(effects, 1);
        assert!(writer.journal.native_startup_uncertain());
        let (_, mut prepared) = frozen_single();
        prepared.intent.bundle.as_mut().unwrap().root_identity = Some((0, 1));
        assert!(
            crate::native_boot::transition::activate_with(
                prepared,
                &mut writer,
                1,
                true,
                |_, _| { panic!("changed generation must never execute") }
            )
            .is_err()
        );
    }
    #[test]
    fn first_load_rechecks_ownership_after_intent_write_before_any_dispatch() {
        let (temp, prepared) = frozen_single();
        let mut writer = Writer {
            journal: Default::default(),
            path: temp.path().join("journal"),
            writes: 0,
            fail_at: 0,
            policies: vec![],
            appear_during_begin: Some(prepared.env.apatch_kpms.join("vpnhide.kpm")),
        };
        assert!(
            crate::native_boot::transition::activate_with(
                prepared,
                &mut writer,
                1,
                true,
                |_, _| { panic!("KPM appeared during journal write; kmod must not dispatch") }
            )
            .is_err()
        );
        assert!(writer.journal.native_startup_uncertain());
    }
    #[test]
    fn boot_and_repair_cannot_recapture_a_replaced_bundled_zygisk_recipient() {
        let (_temp, mut env, root, config, packages, caps) = fixture();
        fs::write(&env.boot_id_path, "12345678-1234-1234-1234-123456789abc").unwrap();
        crate::zygisk::test_fixture(&root);
        crate::zygisk::test_library(&root.join("zygisk/armeabi-v7a.so"), 1, 40);
        fs::write(
            root.join("module.prop"),
            "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
        )
        .unwrap();
        let manifest_path = root.join("payloads/manifest.json");
        let mut manifest: Manifest =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        for payload in &mut manifest.payloads {
            let bytes =
                fs::read(root.join(payload.implementation.relative_path().unwrap())).unwrap();
            payload.bytes = bytes.len() as u64;
            payload.sha256 = hex::encode(Sha256::digest(&bytes));
        }
        fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let prepared = Prepared::bind_bundle(
            env.clone(),
            false,
            facts(),
            None,
            root.clone(),
            verified_catalog(&root).unwrap(),
            &config,
            &packages,
            &caps,
            &support(),
        )
        .unwrap();
        env.bundle_identity = prepared.intent.bundle.clone();
        env.zygisk_module = Some(root.clone());
        let query = |env| {
            let mut boot = NativeBoot::blocked(env, 1, "test".into());
            boot.selection = Some(super::super::super::Selection {
                backend: NativeBackend::Zygisk,
                mode: vpnhide_core_rpc::SelectionMode::Authorized,
                filesystem_hiding: None,
            });
            let mut runner = crate::operation::RealPhaseRunner::new(None, None);
            runner.native = Some(std::cell::RefCell::new(boot));
            runner.native_wire = Some((
                NativeBackend::Zygisk,
                prepared.projected_wire().unwrap().to_owned(),
            ));
            runner.native_intent(&config, vpnhide_core_rpc::OperationId(1))
        };
        assert!(query(env.clone()).is_some());
        fn copy_tree(source: &Path, destination: &Path) {
            fs::create_dir_all(destination).unwrap();
            for entry in fs::read_dir(source).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    copy_tree(&entry.path(), &destination.join(entry.file_name()));
                } else {
                    fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
                }
            }
        }
        let old = root.with_file_name("old-core");
        fs::rename(&root, &old).unwrap();
        copy_tree(&old, &root);
        assert!(query(env).is_none());
        assert!(prepared.validate_binding().is_err());
    }
    #[test]
    fn restart_after_durable_rejection_never_loads_same_or_another_family() {
        fn copy_prepared(p: &Prepared) -> Prepared {
            let mut copy = Prepared::from_plan(
                p.env.clone(),
                p.intent.filesystem_hiding,
                p.facts.clone(),
                None,
                p.plan.clone(),
            )
            .unwrap();
            copy.intent = p.intent.clone();
            copy
        }
        let (temp, prepared) = frozen_single();
        let restart = copy_prepared(&prepared);
        let mut changed = copy_prepared(&prepared);
        changed.intent.bundle.as_mut().unwrap().wire = changed
            .projected_wire()
            .unwrap()
            .replace("debug 0", "debug 1");
        let mut writer = Writer {
            journal: Default::default(),
            path: temp.path().join("journal"),
            writes: 0,
            fail_at: 0,
            policies: vec![],
            appear_during_begin: None,
        };
        let mut calls = 0;
        let boot = crate::native_boot::transition::activate_with(
            prepared,
            &mut writer,
            1,
            true,
            |p, e| {
                calls += 1;
                rejected(p, e, true)
            },
        )
        .unwrap();
        assert!(matches!(
            boot.status.outcome,
            vpnhide_core_rpc::NativeBootOutcome::LoadFailed {
                backend: NativeBackend::Kmod,
                ..
            }
        ));
        writer.journal = crate::journal::read(&writer.path).unwrap();
        assert!(!writer.journal.native_startup_uncertain());
        assert!(changed.admit(&writer.journal, true).is_err());
        assert!(
            crate::native_boot::transition::activate_with(restart, &mut writer, 2, true, |_, _| {
                calls += 1;
                panic!("a retained rejection cannot dispatch another attempt")
            },)
            .is_err()
        );
        assert_eq!(calls, 1);
        assert_eq!(writer.policies.len(), 1);
        assert_eq!(
            writer
                .journal
                .native_load_budget
                .as_ref()
                .unwrap()
                .attempted,
            [LoadableKernelBackend::Kmod]
        );
    }
    #[test]
    fn managed_residue_before_or_after_intent_never_dispatches_a_kernel_load() {
        for after_begin in [false, true] {
            let (temp, prepared) = frozen_single();
            let residue = prepared
                .env
                .modules
                .as_ref()
                .unwrap()
                .join(vpnhide_protocol::zygisk_activation::MANAGED_MODULE_ID)
                .join("module.prop");
            if !after_begin {
                fs::create_dir_all(residue.parent().unwrap()).unwrap();
                fs::write(&residue, b"id=unowned").unwrap();
            }
            let mut writer = Writer {
                journal: Default::default(),
                path: temp.path().join("journal"),
                writes: 0,
                fail_at: 0,
                policies: vec![],
                appear_during_begin: after_begin.then_some(residue),
            };
            let mut effects = 0;
            let result = crate::native_boot::transition::activate_with(
                prepared,
                &mut writer,
                1,
                false,
                |p, e| {
                    effects += 1;
                    rejected(p, e, true)
                },
            );
            assert_eq!(effects, 0);
            assert_eq!(
                result.err(),
                Some(if after_begin {
                    vpnhide_core_rpc::PhaseOutcome::Unknown
                } else {
                    vpnhide_core_rpc::PhaseOutcome::FailedKnown
                })
            );
            assert_eq!(writer.journal.native_startup_uncertain(), after_begin);
            assert_eq!(writer.journal.native_load_budget.is_some(), after_begin);
        }
    }
}
