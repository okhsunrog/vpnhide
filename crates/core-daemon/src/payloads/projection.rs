//! One canonical policy and one PackageManager snapshot, projected independently
//! for each implementation. This retains the existing semantic family mapping;
//! comparing libc hook IDs to kernel hook IDs would reject a valid alternative.
use vpnhide_activator::PackageUidMap;
use vpnhide_core_rpc::NativeBackend;
use vpnhide_protocol::hook_ids::Hook;

use super::selection::Policy;
use crate::activation::{ProjectionError, capacity_report};
use crate::runtime::ProjectionInputs;

#[derive(Debug, Clone)]
pub struct Projection {
    pub wire: String,
    pub requirements: Policy,
}

pub(crate) fn project(
    inputs: &ProjectionInputs<'_>,
    backend: NativeBackend,
    packages: &PackageUidMap,
) -> Result<Projection, ProjectionError> {
    let config = inputs.policy().map_err(ProjectionError::Failed)?;
    let wire =
        vpnhide_activator::project_native_with_resolver_for_family(config, packages, backend)
            .map_err(|error| ProjectionError::Capacity(capacity_report(&error)))?;
    let parsed = vpnhide_protocol::parse_config(wire.as_bytes())
        .ok_or_else(|| ProjectionError::Failed("invalid projected native policy".into()))?;
    let mut required_hooks = parsed
        .targets
        .iter()
        .fold(parsed.default_mask, |mask, target| mask | target.hookmask);
    // Builtin reports the path bit only *after* a UID mask enables it. At
    // boot the mask is empty. Keep the bit on the wire and check the resulting
    // status in NativeFilesystemSetup. For kmod/KPM it is a load-time gate.
    if backend == NativeBackend::Builtin
        || (matches!(backend, NativeBackend::Kmod | NativeBackend::Kpm)
            && !config
                .settings
                .optional_features
                .contains(crate::config_edit::FILESYSTEM_FEATURE))
    {
        required_hooks &= !Hook::FilesystemIfacePaths.bit();
    }
    let requirements = Policy {
        resolved: true,
        targets: parsed.targets.len() as u32,
        wire_bytes: wire.len() as u32,
        default_mask: parsed.default_mask,
        required_hooks,
    };
    Ok(Projection { wire, requirements })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpnhide_core_rpc::{AppConfig, CanonicalConfig, NativeRole};

    fn policy() -> (CanonicalConfig, PackageUidMap) {
        let mut config = CanonicalConfig::default();
        config.apps.insert(
            "com.example".into(),
            AppConfig {
                native: NativeRole {
                    enabled: true,
                    kernel: None,
                    zygisk: None,
                },
                ..Default::default()
            },
        );
        (
            config,
            vpnhide_activator::parse_pm_packages("package:com.example uid:10123,110123\n"),
        )
    }

    #[test]
    fn families_use_the_same_profile_inventory_but_distinct_hook_requirements() {
        let (config, packages) = policy();
        let inputs = ProjectionInputs::new(&config);
        let kernel = project(&inputs, NativeBackend::Builtin, &packages).unwrap();
        let libc = project(&inputs, NativeBackend::Zygisk, &packages).unwrap();
        let uids = |p: &Projection| {
            vpnhide_protocol::parse_config(p.wire.as_bytes())
                .unwrap()
                .targets
                .into_iter()
                .map(|t| t.uid)
                .collect::<Vec<_>>()
        };
        assert_eq!(uids(&kernel), vec![10123, 110123]);
        assert_eq!(uids(&kernel), uids(&libc));
        assert_ne!(kernel.requirements.required_hooks & Hook::DevIoctl.bit(), 0);
        assert_eq!(libc.requirements.required_hooks & Hook::DevIoctl.bit(), 0);
        assert_ne!(
            libc.requirements.required_hooks & Hook::ZygiskIoctl.bit(),
            0
        );
        assert_eq!(kernel.requirements.default_mask, 0);
    }

    #[test]
    fn builtin_boot_defers_only_the_runtime_path_bit_until_after_delivery() {
        let (mut config, packages) = policy();
        config
            .settings
            .optional_features
            .insert(crate::config_edit::FILESYSTEM_FEATURE.into());
        let inputs = ProjectionInputs::new(&config);
        let paths = Hook::FilesystemIfacePaths.bit();
        for backend in [
            NativeBackend::Builtin,
            NativeBackend::Kmod,
            NativeBackend::Kpm,
        ] {
            let projected = project(&inputs, backend, &packages).unwrap();
            let wire = vpnhide_protocol::parse_config(projected.wire.as_bytes()).unwrap();
            assert!(
                wire.targets
                    .iter()
                    .all(|target| target.hookmask & paths != 0)
            );
            let required = projected.requirements.required_hooks;
            assert_eq!(required & paths != 0, backend != NativeBackend::Builtin);
            assert_ne!(required & Hook::DevIoctl.bit(), 0);
        }
    }

    #[test]
    fn load_time_filesystem_gate_is_not_mistaken_for_missing_required_coverage() {
        let (mut config, packages) = policy();
        let disabled = project(
            &ProjectionInputs::new(&config),
            NativeBackend::Kmod,
            &packages,
        )
        .unwrap();
        assert_eq!(
            disabled.requirements.required_hooks & Hook::FilesystemIfacePaths.bit(),
            0
        );
        assert_ne!(
            vpnhide_protocol::parse_config(disabled.wire.as_bytes())
                .unwrap()
                .targets[0]
                .hookmask
                & Hook::FilesystemIfacePaths.bit(),
            0
        );
        config
            .settings
            .optional_features
            .insert(crate::config_edit::FILESYSTEM_FEATURE.into());
        let enabled = project(
            &ProjectionInputs::new(&config),
            NativeBackend::Kmod,
            &packages,
        )
        .unwrap();
        assert_ne!(
            enabled.requirements.required_hooks & Hook::FilesystemIfacePaths.bit(),
            0
        );
    }
}
