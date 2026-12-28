//! Read applicability inputs, never installed-hook success. No APK/UI dependency.
use std::{fs, io, path::Path};
use vpnhide_diagnostic_model::FrameworkCoverage;
use vpnhide_loader_ipc::image;

#[cfg(target_os = "android")]
pub(super) fn sdk() -> Option<u32> {
    let mut value = [0 as libc::c_char; 92];
    let length = unsafe {
        libc::__system_property_get(c"ro.build.version.sdk".as_ptr(), value.as_mut_ptr())
    };
    if length <= 0 || length as usize >= value.len() {
        return None;
    }
    let value = unsafe { std::ffi::CStr::from_ptr(value.as_ptr()) };
    value.to_str().ok()?.parse().ok()
}
#[cfg(not(target_os = "android"))]
pub(super) fn sdk() -> Option<u32> {
    None
}

fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other("unexpected framework marker type")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}
pub(super) fn framework_reported(state: &Path, boot: &str) -> io::Result<bool> {
    let raw = image::bounded_text(
        state,
        vpnhide_protocol::telemetry::MAX_TELEMETRY_BYTES as u64,
    )?;
    Ok(!boot.is_empty()
        && vpnhide_protocol::telemetry::metadata(&raw)
            .get("boot_id")
            .is_some_and(|id| id == boot))
}

pub(super) fn framework_at(modules: &Path, state: &Path, boot: &Path) -> FrameworkCoverage {
    let current = image::bounded_text(boot, 128).unwrap_or_default();
    let telemetry = framework_reported(state, current.trim());
    if matches!(telemetry, Ok(true)) {
        // This can only add expected checks. It never authorizes a fixture or
        // substitutes telemetry for actual observations in an assessment.
        return FrameworkCoverage::Expected;
    }
    let mut disabled = false;
    for id in crate::device_probes::FRAMEWORK_MODULE_IDS {
        let path = modules.join(id);
        match present(&path.join("module.prop")) {
            Ok(true) => match present(&path.join("disable")) {
                Ok(false) => return FrameworkCoverage::Expected,
                Ok(true) => disabled = true,
                Err(_) => return FrameworkCoverage::Unknown,
            },
            Ok(false) => {}
            Err(_) => return FrameworkCoverage::Unknown,
        }
    }
    if telemetry.is_err_and(|error| error.kind() != io::ErrorKind::NotFound) {
        FrameworkCoverage::Unknown
    } else if disabled {
        FrameworkCoverage::Disabled
    } else {
        FrameworkCoverage::Absent
    }
}
pub(super) fn framework() -> FrameworkCoverage {
    framework_at(
        Path::new(crate::service::MODULES_ROOT),
        Path::new("/data/system/vpnhide_lsposed_state"),
        Path::new(crate::native_boot::BOOT_ID_PATH),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absent_unknown_disabled_and_live_providers_are_distinct_from_successful_hooks() {
        let root = tempfile::tempdir().unwrap();
        let modules = root.path().join("modules");
        let status = root.path().join("status");
        let boot = root.path().join("boot");
        fs::write(&boot, "boot-current\n").unwrap();
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Absent
        );
        let module = modules.join("zygisk_vector");
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join("module.prop"), "id=zygisk_vector\n").unwrap();
        // Missing status/installed hooks must keep the provider expected.
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Expected
        );
        fs::write(module.join("disable"), "").unwrap();
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Disabled
        );
        fs::write(&status, "meta boot_id boot-old\n").unwrap();
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Disabled
        );
        fs::write(&status, "meta boot_id boot-current\n").unwrap();
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Expected
        );
        fs::remove_file(&status).unwrap();
        fs::create_dir(&status).unwrap();
        assert_eq!(
            framework_at(&modules, &status, &boot),
            FrameworkCoverage::Unknown
        );
    }
}
