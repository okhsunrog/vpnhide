//! Read-only capability evidence for bundled selection. File availability and
//! root-manager names are not runtime readiness. Observations do not prove that
//! an eventual load will satisfy ABI/signature checks or hide VPN state in apps.
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::Abi;
use super::kmi::{LinuxSeries, series};
use super::selection::{Capabilities, Ownership, Runtime};
use crate::native_boot::{KernelFact, KpmFact, NativeEnv, ScanFacts};
use vpnhide_core_rpc::NativeBackend;

fn option(config: &str, name: &str) -> Option<bool> {
    let yes = format!("{name}=y");
    let no = format!("{name}=n");
    let unset = format!("# {name} is not set");
    let mut values = config.lines().filter_map(|line| {
        if line == yes {
            Some(true)
        } else if line == unset || line == no {
            Some(false)
        } else {
            None
        }
    });
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn module_loading(release: &str, config: Option<&str>, disabled: Option<&str>) -> Runtime {
    if disabled.map(str::trim) == Some("1") {
        return Runtime::Unsupported;
    }
    let Some(config) = config else {
        return Runtime::Unknown;
    };
    if option(config, "CONFIG_MODULE_SIG_FORCE") == Some(true) {
        return Runtime::Unsupported;
    }
    let required = ["CONFIG_MODULES", "CONFIG_KPROBES", "CONFIG_KRETPROBES"];
    // Both 6.12 profiles use Android's normalized CFI. A mismatch can panic
    // at init_module before any driver code runs, even with matching CRCs.
    let cfi: &[&str] = match series(release) {
        Some(LinuxSeries {
            major: 6,
            minor: 12,
        }) => &["CONFIG_CFI_CLANG", "CONFIG_CFI_ICALL_NORMALIZE_INTEGERS"],
        _ => &[],
    };
    let mut unknown = disabled.map(str::trim) != Some("0");
    for key in required.iter().chain(cfi) {
        match option(config, key) {
            Some(false) => return Runtime::Unsupported,
            None => unknown = true,
            Some(true) => {}
        }
    }
    if unknown {
        Runtime::Unknown
    } else {
        Runtime::Ready
    }
}

fn bounded_text(path: &Path, limit: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= limit).then_some(text)
}

fn kernel_config(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(file)
        .take(1024 * 1024 + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= 1024 * 1024).then_some(text)
}

/// Positive loader evidence in a root-owned zygote, not installed module names.
/// Unknown is deliberate: unrecognized/masked mappings are not proof of absence.
pub fn zygisk_loader(proc_root: &Path) -> Runtime {
    zygisk_loader_owned_by(proc_root, 0)
}

/// Shipping both libraries does not imply a mixed-ABI runtime. Only a positive
/// 64-only zygote configuration plus consistent live inventory removes the
/// 32-bit proof requirement. Missing/conflicting observations stay conservative.
pub fn needs_arm32_zygisk(proc_root: &Path, zygote_property: Option<&str>) -> bool {
    needs_arm32_owned_by(proc_root, zygote_property, 0)
}

fn needs_arm32_owned_by(proc_root: &Path, property: Option<&str>, owner: u32) -> bool {
    if property != Some("zygote64") {
        return true;
    }
    let Ok(entries) = fs::read_dir(proc_root) else {
        return true;
    };
    let mut seen64 = false;
    for (count, entry) in entries.enumerate() {
        if count >= 4096 {
            return true;
        }
        let Ok(entry) = entry else {
            return true;
        };
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let Ok(prefix) = process_prefix(&entry, owner) else {
            return true;
        };
        if prefix.is_empty() {
            continue;
        }
        let Some(end) = prefix.iter().position(|b| *b == 0) else {
            return true;
        };
        match &prefix[..end] {
            b"zygote64" => seen64 = true,
            b"zygote" | b"zygote32" => return true,
            _ => {}
        }
    }
    !seen64
}

// Processes frequently exit between readdir and the cmdline read at boot.
// Only ignore a vanished PID. A still-present process with an unreadable
// cmdline can be a secondary zygote and must keep the conservative result.
fn process_prefix(entry: &fs::DirEntry, owner: u32) -> std::io::Result<Vec<u8>> {
    let read = || {
        let metadata = entry.metadata()?;
        let mut prefix = Vec::new();
        if metadata.uid() == owner && metadata.is_dir() {
            File::open(entry.path().join("cmdline"))?
                .take(256)
                .read_to_end(&mut prefix)?;
        }
        Ok(prefix)
    };
    match read() {
        Err(_)
            if fs::symlink_metadata(entry.path())
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(Vec::new())
        }
        result => result,
    }
}

fn zygisk_loader_owned_by(proc_root: &Path, owner: u32) -> Runtime {
    let Ok(entries) = fs::read_dir(proc_root) else {
        return Runtime::Unknown;
    };
    for entry in entries.take(4096).flatten() {
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        let path = entry.path();
        if !fs::metadata(&path).is_ok_and(|m| m.uid() == owner && m.is_dir()) {
            continue;
        }
        let Some(cmdline) = bounded_text(&path.join("cmdline"), 256) else {
            continue;
        };
        if !matches!(
            cmdline.split('\0').next(),
            Some("zygote" | "zygote64" | "zygote32")
        ) {
            continue;
        }
        let Some(maps) = bounded_text(&path.join("maps"), 1024 * 1024) else {
            continue;
        };
        // NeoZygisk's named library is positive loader evidence only. Other
        // providers/anonymized mappings remain Unknown, never guessed from names
        // of installed manager modules. See upstream NeoZygisk release notes.
        if maps.lines().any(|line| {
            line.split_whitespace()
                .any(|part| part.ends_with("/libzygisk.so"))
        }) {
            return Runtime::Ready;
        }
    }
    Runtime::Unknown
}

pub(crate) fn observe(env: &NativeEnv, facts: &ScanFacts, zygisk: Runtime) -> Capabilities {
    let uname = vpnhide_activator::sys::uname().unwrap_or_default();
    let config = kernel_config(Path::new(crate::native_boot::CONFIG_GZ));
    let disabled = bounded_text(Path::new("/proc/sys/kernel/modules_disabled"), 16);
    let kpm = match &facts.kpm {
        KpmFact::Absent | KpmFact::Live => match vpnhide_activator::running_kernel_kpm_support() {
            Ok((_, true)) => Runtime::Ready,
            Ok((_, false)) => Runtime::Unsupported,
            Err(_) => Runtime::Unknown,
        },
        KpmFact::NoRuntime | KpmFact::NotManaged => Runtime::Absent,
        KpmFact::AuthFailed(_) => Runtime::AuthenticationRequired,
        KpmFact::Incompatible { .. } => Runtime::Unsupported,
        KpmFact::Broken(_) | KpmFact::Unrecognized(_) => Runtime::Unknown,
    };
    let ownership = ownership(env, facts);
    Capabilities {
        // This is the Core executable/userspace ABI, not uname's kernel ABI.
        // A 32-bit Core on a 64-bit kernel conservatively cannot select our
        // ARM64-only ko/KPM payloads; it retains applicable userspace backends.
        abi: if cfg!(target_arch = "aarch64") {
            Abi::Arm64
        } else {
            Abi::Arm32
        },
        module_loading: module_loading(&uname.release, config.as_deref(), disabled.as_deref()),
        kernel_release: uname.release,
        kernel_machine: uname.machine,
        module_evidence: super::standard_modules::observe(),
        builtin: if facts.kernel == KernelFact::Builtin {
            Runtime::Ready
        } else {
            Runtime::Absent
        },
        kpm,
        zygisk,
        needs_arm32_zygisk: needs_arm32_zygisk(
            Path::new("/proc"),
            vpnhide_activator::sys::property("ro.zygote").as_deref(),
        ),
        ownership,
    }
}

/// Boot admission needs the same exclusion check as selection, without
/// evaluating unrelated kernel build options or probing all zygotes.
pub(crate) fn ownership(env: &NativeEnv, facts: &ScanFacts) -> Ownership {
    if crate::native_boot::managed_projection_may_exist(env)
        && !env.modules.as_deref().is_some_and(|modules| {
            env.zygisk_installation
                .as_ref()
                .is_some_and(|loader| loader.owns_projection(modules))
        })
    {
        return Ownership::Unknown;
    }
    resident_ownership(
        facts,
        env.modules
            .as_deref()
            .is_some_and(|path| !crate::native_boot::obsolete_modules(path).is_empty()),
    )
}

pub(crate) fn resident_ownership(facts: &ScanFacts, obsolete: bool) -> Ownership {
    let live = facts.live();
    if !facts.installed.is_empty()
        || (facts.kpm_may_be_live && !facts.kpm_live())
        || matches!(
            facts.kernel,
            KernelFact::Foreign(_) | KernelFact::Unreadable(_)
        )
        || matches!(
            facts.kpm,
            KpmFact::AuthFailed(_) | KpmFact::Broken(_) | KpmFact::Incompatible { .. }
        )
        || (matches!(facts.kpm, KpmFact::Unrecognized(_))
            && (facts.kernel != KernelFact::Builtin || facts.kpm_may_be_live))
        || obsolete
    {
        Ownership::Unknown
    } else {
        match live.as_slice() {
            [] => Ownership::Clear,
            [backend] => Ownership::Resident(*backend),
            _ => Ownership::Unknown,
        }
    }
}

/// A resident backend must still pass its own complete projection and coverage
/// checks; residency alone never overrides rejection or permits a second backend.
pub fn resident_eligible(
    assessment: &super::selection::Assessment,
    backend: NativeBackend,
) -> bool {
    assessment
        .candidates
        .iter()
        .any(|candidate| candidate.backend == backend && candidate.eligibility.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsupported_driver_retains_only_verified_builtin_residency_without_claiming_clear() {
        let mut facts = ScanFacts {
            installed: vec![],
            staged: vec![],
            kernel: KernelFact::Builtin,
            kpm: KpmFact::Unrecognized("driver ABI".into()),
            kpm_may_be_live: false,
            kpm_filesystem_hiding: None,
        };
        assert_eq!(
            resident_ownership(&facts, false),
            Ownership::Resident(NativeBackend::Builtin)
        );
        for kernel in [KernelFact::Absent, KernelFact::Kmod] {
            facts.kernel = kernel;
            assert_eq!(resident_ownership(&facts, false), Ownership::Unknown);
        }
        facts.kernel = KernelFact::Builtin;
        facts.kpm_may_be_live = true;
        assert_eq!(resident_ownership(&facts, false), Ownership::Unknown);
        facts.kpm_may_be_live = false;
        facts.kpm = KpmFact::Broken("positive runtime, LIST failed".into());
        assert_eq!(resident_ownership(&facts, false), Ownership::Unknown);
    }
    #[test]
    fn positive_kpm_inventory_without_a_driver_is_never_clear_ownership() {
        let facts = ScanFacts {
            installed: vec![],
            staged: vec![],
            kernel: KernelFact::Absent,
            kpm: KpmFact::NoRuntime,
            kpm_may_be_live: true,
            kpm_filesystem_hiding: None,
        };
        assert_eq!(resident_ownership(&facts, false), Ownership::Unknown);
    }
    #[test]
    fn actual_zygote_layout_controls_required_abis_not_the_shipping_set() {
        let root = tempfile::tempdir().unwrap();
        let process = root.path().join("123");
        fs::create_dir(&process).unwrap();
        let owner = fs::metadata(&process).unwrap().uid();
        fs::write(process.join("cmdline"), b"zygote64\0").unwrap();
        assert!(!needs_arm32_owned_by(root.path(), Some("zygote64"), owner));
        for property in [
            None,
            Some("zygote64_32"),
            Some("zygote32_64"),
            Some("unknown"),
        ] {
            assert!(needs_arm32_owned_by(root.path(), property, owner));
        }
        fs::create_dir(root.path().join("124")).unwrap();
        fs::write(root.path().join("124/cmdline"), b"zygote32\0").unwrap();
        assert!(needs_arm32_owned_by(root.path(), Some("zygote64"), owner));
        fs::remove_file(root.path().join("124/cmdline")).unwrap();
        assert!(needs_arm32_owned_by(root.path(), Some("zygote64"), owner));
    }
    #[test]
    fn exited_pid_is_not_evidence_of_a_secondary_zygote() {
        let root = tempfile::tempdir().unwrap();
        let pid = root.path().join("234");
        fs::create_dir(&pid).unwrap();
        let owner = fs::metadata(&pid).unwrap().uid();
        let entry = fs::read_dir(root.path()).unwrap().next().unwrap().unwrap();
        assert!(
            process_prefix(&entry, owner).is_err(),
            "missing cmdline on a live PID"
        );
        fs::remove_dir(&pid).unwrap();
        assert!(process_prefix(&entry, owner).unwrap().is_empty());
        assert!(
            needs_arm32_owned_by(root.path(), Some("zygote64"), owner),
            "still need positive evidence of a 64-bit zygote"
        );
        fs::create_dir(&pid).unwrap();
        fs::write(pid.join("cmdline"), b"zygote32\0").unwrap();
        assert_eq!(process_prefix(&entry, owner).unwrap(), b"zygote32\0");
    }
    #[test]
    fn loader_evidence_requires_owned_zygote_mapping_not_manager_files() {
        let root = tempfile::tempdir().unwrap();
        let process = root.path().join("123");
        fs::create_dir(&process).unwrap();
        let owner = fs::metadata(&process).unwrap().uid();
        fs::write(process.join("cmdline"), b"unrelated\0").unwrap();
        fs::write(
            process.join("maps"),
            "a-b r-xp 0000 00:00 0 /data/adb/neozygisk/lib64/libzygisk.so\n",
        )
        .unwrap();
        assert_eq!(zygisk_loader_owned_by(root.path(), owner), Runtime::Unknown);
        fs::write(process.join("cmdline"), b"zygote64\0").unwrap();
        assert_eq!(zygisk_loader_owned_by(root.path(), owner), Runtime::Ready);
        assert_eq!(
            zygisk_loader_owned_by(root.path(), owner.wrapping_add(1)),
            Runtime::Unknown
        );
        fs::write(process.join("maps"), "anonymous provider mapping\n").unwrap();
        assert_eq!(zygisk_loader_owned_by(root.path(), owner), Runtime::Unknown);
    }

    #[test]
    fn normalized_cfi_is_required_for_both_612_profiles() {
        let common =
            "CONFIG_MODULES=y\nCONFIG_KPROBES=y\nCONFIG_KRETPROBES=y\nCONFIG_CFI_CLANG=y\n";
        for release in ["6.12.92-android16-6-gabc", "6.12.97-android16-7-gabc"] {
            let check =
                |extra: &str| module_loading(release, Some(&format!("{common}{extra}")), Some("0"));
            assert_eq!(
                check("CONFIG_CFI_ICALL_NORMALIZE_INTEGERS=y"),
                Runtime::Ready
            );
            assert_eq!(
                check("# CONFIG_CFI_ICALL_NORMALIZE_INTEGERS is not set"),
                Runtime::Unsupported
            );
            assert_eq!(check(""), Runtime::Unknown);
        }
        assert_eq!(
            module_loading("6.6.143-android15-8", Some(common), Some("0")),
            Runtime::Ready
        );
    }

    #[test]
    fn required_kernel_configuration_is_not_inferred_from_missing_evidence() {
        let check = |config: Option<&str>, disabled: Option<&str>| {
            module_loading("6.1.157-android14", config, disabled)
        };
        let config = "CONFIG_MODULES=y\nCONFIG_KPROBES=y\nCONFIG_KRETPROBES=y\n";
        assert_eq!(check(Some(config), Some("0\n")), Runtime::Ready);
        assert_eq!(check(None, Some("0")), Runtime::Unknown);
        assert_eq!(check(Some(config), None), Runtime::Unknown);
        assert_eq!(check(Some(config), Some("1")), Runtime::Unsupported);
        assert_eq!(
            check(
                Some(&format!("{config}CONFIG_MODULE_SIG_FORCE=y\n")),
                Some("0")
            ),
            Runtime::Unsupported
        );
        assert_eq!(
            check(
                Some(&config.replace("CONFIG_KRETPROBES=y", "# CONFIG_KRETPROBES is not set")),
                Some("0")
            ),
            Runtime::Unsupported
        );
        assert_eq!(
            check(Some(&format!("{config}CONFIG_KPROBES=y\n")), Some("0")),
            Runtime::Unknown
        );
    }
}
