//! Read-only native KPM inventory. Executed before threads in a bounded child:
//! seccomp/SIGSYS or a vendor ioctl cannot kill or hang the Core writer.
//! SukiSU ABI source: 48b5e405271caf2d6a0fe9cf5c787090c4f9d67e;
//! KPatch-Next: 456744b29efb9989445463ab29e368fa59a103c4.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub runtime_present: bool,
    pub driver_unrecognized: bool,
    pub vpnhide_loaded: bool,
}

fn architecture_observation(android: bool, arch: &str) -> Option<Inventory> {
    if android && arch == "arm" {
        // A compat userspace syscall45 is not the ARM64 KernelPatch syscall.
        // This cannot establish absence of a resident ARM64 KPM runtime.
        return Some(Inventory {
            driver_unrecognized: true,
            ..Default::default()
        });
    }
    if !android || arch != "aarch64" {
        // KernelPatch is ARM64-only. An x86 test engine is not an ARM compat
        // process, and must not report an unrecognized ARM64 KPM driver.
        return Some(Inventory::default());
    }
    None
}

pub(crate) fn observe(next: bool) -> crate::Result<Inventory> {
    if let Some(observation) =
        architecture_observation(cfg!(target_os = "android"), std::env::consts::ARCH)
    {
        return Ok(observation);
    }
    let out = crate::output_with_timeout(
        std::process::Command::new(std::env::current_exe()?).args([
            "probe",
            "native-kpm-inventory",
            if next { "next" } else { "no-next" },
        ]),
        crate::CHILD_COMMAND_TIMEOUT,
    )?;
    if !out.status.success() || out.stdout.len() > 1024 {
        return Err(format!("native KPM inventory unavailable: {}", out.status).into());
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

#[cfg(test)]
mod architecture_tests {
    use super::*;

    #[test]
    fn arm_compat_uncertainty_is_not_an_x86_runtime_and_hosts_never_probe_android_syscalls() {
        assert_eq!(architecture_observation(true, "aarch64"), None);
        assert!(
            architecture_observation(true, "arm")
                .unwrap()
                .driver_unrecognized
        );
        for (android, arch) in [(true, "x86_64"), (true, "x86"), (false, "aarch64")] {
            assert_eq!(
                architecture_observation(android, arch),
                Some(Inventory::default())
            );
        }
    }
}

/// Called only by the daemon's early, single-threaded probe dispatcher.
pub fn child(next: bool) -> i32 {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    let result = native::probe(next);
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    let result: crate::Result<Inventory> = {
        let _ = next;
        Err("native KPM inventory requires Android ARM64".into())
    };
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string(&value).expect("inventory JSON"));
            0
        }
        Err(error) => {
            eprintln!("native KPM inventory: {error}");
            1
        }
    }
}

/// NUM is read on both sides of LIST. Never turn a truncated/racing list into absence.
pub(crate) fn contains(count: i64, after: i64, list: &[u8]) -> crate::Result<bool> {
    if !(0..=128).contains(&count) || count != after || list.len() >= 4096 {
        return Err("KPM inventory count or size is invalid/unstable".into());
    }
    let text = std::str::from_utf8(list)?;
    let names: Vec<_> = text.split_whitespace().collect();
    let unique: std::collections::HashSet<_> = names.iter().copied().collect();
    if names.len() as i64 != count
        || unique.len() != names.len()
        || names.iter().any(|name| {
            name.is_empty()
                || name.len() >= 32
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
    {
        return Err("KPM inventory is malformed, truncated or changed".into());
    }
    Ok(names.contains(&crate::KPM_NAME))
}

#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
#[repr(C)]
#[derive(Default)]
struct Extension {
    id: u32,
    op: u32,
    supported: u32,
    api_version: u32,
    value: u64,
    user_ptr: u64,
}

// KernelSU and Next v3.3 added a sized GET_INFO with a UAPI version.
// GET_VERSION_TAG is a Next extension. Neither field identifies KPM.
#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
mod ksu {
    use super::Extension;
    use std::io;

    const GET_INFO: u32 = 0x8010_4b02;
    const GET_INFO_LEGACY: u32 = 0x8000_4b02;

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Driver {
        SukiV2,
        WithoutExtensions,
        Unrecognized,
    }

    fn valid_tag(tag: [u8; 32]) -> bool {
        std::ffi::CStr::from_bytes_until_nul(&tag).is_ok_and(|tag| {
            let name = tag.to_bytes();
            matches!(name, [b'v', b'0'..=b'9', ..])
                && name.contains(&b'.')
                && name.iter().all(u8::is_ascii_graphic)
        })
    }

    // SukiSU-Nova v3.0.0 registers "kpm" even without CONFIG_KPM.
    // Only consult GET after the version ioctl explicitly reports disabled
    // I/O. A zero value alone can also mean a bridge ABI mismatch.
    pub(super) fn disabled_kpm(
        error: &(dyn std::error::Error + 'static),
        get: impl FnOnce(&mut Extension) -> io::Result<()>,
    ) -> bool {
        if error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::raw_os_error)
            != Some(libc::EOPNOTSUPP)
        {
            return false;
        }
        let mut state = Extension {
            id: 0, // KSU_EXTENSION_KPM
            op: 1, // KSU_EXTENSION_GET
            api_version: 2,
            value: u64::MAX,
            ..Default::default()
        };
        get(&mut state).is_ok()
            && state.id == 0
            && state.api_version == 2
            && state.supported & 1 != 0
            && state.value == 0
    }

    pub(super) fn identify(
        mut info: impl FnMut(u32) -> io::Result<[u32; 4]>,
        extension_abi: impl FnOnce() -> io::Result<u32>,
        next_tag: impl FnOnce() -> io::Result<[u8; 32]>,
    ) -> Driver {
        let (details, versioned) = match info(GET_INFO) {
            Ok(reply) if reply[3] != 0 => (reply, true),
            Err(e) if e.raw_os_error() == Some(libc::ENOTTY) => match info(GET_INFO_LEGACY) {
                Ok(reply) => (reply, false),
                Err(_) => return Driver::Unrecognized,
            },
            _ => return Driver::Unrecognized,
        };
        if details[0] == 0 || details[2] == 0 {
            return Driver::Unrecognized;
        }
        match extension_abi() {
            Ok(2) => Driver::SukiV2,
            // Upstream KernelSU and BakaSU explicitly report ENOTTY for
            // both optional requests. Legacy GET_INFO alone is ambiguous.
            // Don't treat a permission error or a malformed tag as absence.
            Err(e) if e.raw_os_error() == Some(libc::ENOTTY) => match next_tag() {
                Ok(tag) if valid_tag(tag) => Driver::WithoutExtensions,
                Err(e) if versioned && e.raw_os_error() == Some(libc::ENOTTY) => {
                    Driver::WithoutExtensions
                }
                _ => Driver::Unrecognized,
            },
            _ => Driver::Unrecognized,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Driver::*, *};

        fn unsupported<T>() -> io::Result<T> {
            Err(io::Error::from_raw_os_error(libc::ENOTTY))
        }
        fn tag() -> io::Result<[u8; 32]> {
            let mut bytes = [0; 32];
            bytes[..6].copy_from_slice(b"v3.4.2");
            Ok(bytes)
        }

        #[test]
        fn next_with_legacy_or_sized_info_does_not_require_a_suki_extension() {
            for uapi in [2, 4, 5, 6, 7] {
                let info = |request| {
                    assert_eq!(request, 0x8010_4b02);
                    Ok([33776, 0x20, 10004, uapi])
                };
                assert_eq!(identify(info, unsupported, tag), WithoutExtensions);
            }
            let legacy = |request| match request {
                0x8010_4b02 => unsupported(),
                0x8000_4b02 => Ok([32000, 1, 10004, 0]),
                _ => panic!("unexpected request"),
            };
            assert_eq!(identify(legacy, unsupported, tag), WithoutExtensions);
        }

        #[test]
        fn upstream_kernel_su_has_a_versioned_info_reply_but_no_next_tag() {
            // KernelSU v3.3.2 and a later build with KSU_FEATURE_MAX = 10004.
            // The feature count is not a reliable way to identify a fork.
            for fields in [[32767, 0x31, 7, 7], [32818, 0, 10004, 7], [35341, 1, 7, 7]] {
                let info = |request| {
                    assert_eq!(request, GET_INFO);
                    Ok(fields)
                };
                assert_eq!(identify(info, unsupported, unsupported), WithoutExtensions);
            }
        }

        #[test]
        fn missing_evidence_or_an_unknown_extension_keeps_the_ownership_fence() {
            let info = |_| Ok([33776, 0, 10004, 7]);
            let no_tag = || panic!("driver tag cannot resolve this result");
            assert_eq!(identify(info, || Ok(2), no_tag), SukiV2);
            assert_eq!(identify(info, || Ok(3), no_tag), Unrecognized);
            for err in [libc::EPERM, libc::EACCES, libc::EINVAL, libc::EIO] {
                let failed = || Err(io::Error::from_raw_os_error(err));
                assert_eq!(identify(info, failed, no_tag), Unrecognized);
                assert_eq!(
                    identify(
                        |_| Err(io::Error::from_raw_os_error(err)),
                        || panic!(),
                        no_tag
                    ),
                    Unrecognized
                );
            }
            let legacy = |request| match request {
                GET_INFO => unsupported(),
                GET_INFO_LEGACY => Ok([32000, 1, 10004, 0]),
                _ => panic!(),
            };
            assert_eq!(identify(legacy, unsupported, unsupported), Unrecognized);
            for err in [libc::EPERM, libc::EACCES, libc::EINVAL, libc::EIO] {
                let failed = || Err(io::Error::from_raw_os_error(err));
                assert_eq!(identify(info, unsupported, failed), Unrecognized);
            }
            assert_eq!(identify(info, unsupported, || Ok([0; 32])), Unrecognized);
            assert_eq!(identify(info, unsupported, || Ok([b'v'; 32])), Unrecognized);
            for fields in [[0, 0, 1, 7], [20000, 0, 1, 0], [20000, 0, 0, 7]] {
                assert_eq!(identify(|_| Ok(fields), || panic!(), no_tag), Unrecognized);
            }
        }

        #[test]
        fn registered_kpm_requires_unsupported_io_and_explicit_zero() {
            let disabled = io::Error::from_raw_os_error(libc::EOPNOTSUPP);
            let denied = io::Error::from_raw_os_error(libc::EACCES);
            assert!(!disabled_kpm(&denied, |_| panic!()));
            assert!(!disabled_kpm(&disabled, |_| Err(denied)));
            assert!(!disabled_kpm(&disabled, |_| Ok(())));
            for (api, supported, value, absent) in [
                (2, 1, 0, true),
                (2, 1, 1, false),
                (2, 0, 0, false),
                (3, 1, 0, false),
            ] {
                assert_eq!(
                    disabled_kpm(&disabled, |state| {
                        assert_eq!((state.id, state.op, state.api_version), (0, 1, 2));
                        state.api_version = api;
                        state.supported = supported;
                        state.value = value;
                        Ok(())
                    }),
                    absent
                );
            }
        }
    }
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod native {
    use super::{Extension, Inventory, contains};
    use crate::Result;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    #[repr(C)]
    #[derive(Default)]
    struct Desc {
        id: u32,
        caps: u32,
        min_api_version: u32,
        forced: u32,
        name: [u8; 32],
    }
    #[repr(C)]
    struct Kpm {
        control_code: u64,
        arg1: u64,
        arg2: u64,
        result_code: u64,
    }
    const EXT: libc::c_int = ((3u32 << 30) | (32 << 16) | (0x4b << 8) | 300) as libc::c_int;
    fn extension(fd: &OwnedFd, command: &mut Extension) -> std::io::Result<()> {
        if unsafe { libc::ioctl(fd.as_raw_fd(), EXT, command) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    fn kpm(fd: &OwnedFd, op: u64, arg1: u64, arg2: u64) -> Result<i32> {
        let mut result = i32::MIN;
        let mut command = Kpm {
            control_code: op,
            arg1,
            arg2,
            result_code: (&raw mut result) as u64,
        };
        extension(
            fd,
            &mut Extension {
                op: 3,
                api_version: 2,
                user_ptr: (&raw mut command) as u64,
                ..Default::default()
            },
        )?;
        if result < 0 {
            return Err(format!("SukiSU KPM operation {op} failed: {result}").into());
        }
        Ok(result)
    }
    fn ctext(buf: &[u8]) -> Result<&[u8]> {
        let end = buf
            .iter()
            .position(|&b| b == 0)
            .ok_or("unterminated KPM output")?;
        Ok(&buf[..end])
    }
    fn suki() -> Result<Inventory> {
        let mut raw_fd: i32 = -1;
        // These are install-driver cookies, NOT Linux reboot magic. On an ordinary
        // kernel the invalid magic returns EINVAL and cannot reboot the device.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_reboot,
                0xdead_beefu32 as libc::c_ulong,
                0xcafe_babeu32 as libc::c_ulong,
                0,
                &raw mut raw_fd,
            )
        };
        // Kprobe-based drivers can install the descriptor on syscall return
        // while Linux still returns EINVAL. Follow ksud's descriptor check.
        if raw_fd < 0 {
            let error = std::io::Error::last_os_error();
            return if rc < 0 && error.raw_os_error() == Some(libc::EINVAL) {
                Ok(Inventory::default())
            } else {
                Err(format!("KSU driver discovery unavailable: {error}").into())
            };
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        use super::ksu::{self, Driver};
        let driver = ksu::identify(
            |request| {
                let mut info = [0u32; 4];
                // Both GET_INFO variants fit in this buffer.
                if unsafe { libc::ioctl(fd.as_raw_fd(), request as libc::c_int, &raw mut info) }
                    != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(info)
            },
            || {
                let mut probe = Extension {
                    id: u32::MAX,
                    op: 5,
                    ..Default::default()
                };
                extension(&fd, &mut probe)?;
                Ok(probe.api_version)
            },
            || {
                const GET_VERSION_TAG: libc::c_int = 0x8000_4b63u32 as libc::c_int;
                let mut tag = [0xffu8; 32];
                if unsafe { libc::ioctl(fd.as_raw_fd(), GET_VERSION_TAG, &raw mut tag) } != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(tag)
            },
        );
        match driver {
            Driver::WithoutExtensions => return Ok(Inventory::default()),
            Driver::Unrecognized => {
                return Ok(Inventory {
                    driver_unrecognized: true,
                    ..Default::default()
                });
            }
            Driver::SukiV2 => {}
        }
        let mut found = None;
        let mut ended = false;
        for index in 0..32u64 {
            let mut desc = Desc::default();
            let mut cmd = Extension {
                id: u32::MAX,
                op: 6,
                api_version: 2,
                value: index,
                user_ptr: (&raw mut desc) as u64,
                ..Default::default()
            };
            match extension(&fd, &mut cmd) {
                Ok(()) => {
                    if desc.id == 0 {
                        if ctext(&desc.name)? != b"kpm"
                            || desc.caps & 1 == 0
                            || desc.min_api_version > 2
                        {
                            return Err("unrecognized KSU KPM handler".into());
                        }
                        if found.replace(desc).is_some() {
                            return Err("duplicate KPM handler".into());
                        }
                    }
                }
                Err(error) if error.raw_os_error() == Some(libc::ENOENT) => {
                    ended = true;
                    break;
                }
                Err(error) => return Err(error.into()),
            }
        }
        if !ended {
            return Err("KSU handler enumeration exceeded bound".into());
        }
        if found.is_none() {
            return Ok(Inventory::default());
        }
        let mut version = [0u8; 256];
        if let Err(error) = kpm(&fd, 7, version.as_mut_ptr() as u64, version.len() as u64) {
            if ksu::disabled_kpm(error.as_ref(), |state| extension(&fd, state)) {
                return Ok(Inventory::default());
            }
            return Err(error);
        }
        if ctext(&version)?.is_empty() {
            return Err("empty SukiSU KPM version".into());
        }
        let count = kpm(&fd, 3, 0, 0)? as i64;
        let mut list = [0u8; 1024];
        let length = kpm(&fd, 4, list.as_mut_ptr() as u64, list.len() as u64)?;
        let list = ctext(&list)?;
        if length as usize != list.len() {
            return Err("SukiSU KPM LIST length mismatch".into());
        }
        let after = kpm(&fd, 3, 0, 0)? as i64;
        Ok(Inventory {
            runtime_present: true,
            driver_unrecognized: false,
            vpnhide_loaded: contains(count, after, list)?,
        })
    }
    fn next() -> Result<Inventory> {
        let command = |op: u64| (0x000d05u64 << 32) | (0x2026 << 16) | op;
        let call = |op: u64, ptr: *mut u8, size: usize| unsafe {
            libc::syscall(45, std::ptr::null::<u8>(), command(op), ptr, size)
        };
        let hello = call(0x1000, std::ptr::null_mut(), 0);
        if hello != 0x2026_2026 {
            return if hello < 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::EFAULT)
            {
                Ok(Inventory::default())
            } else {
                Err("unrecognized null-key KernelPatch handshake".into())
            };
        }
        let version = call(0x1008, std::ptr::null_mut(), 0);
        if !(0x0a05..=0x00ff_ffff).contains(&version) {
            return Err("invalid KernelPatch version".into());
        }
        let count = call(0x1030, std::ptr::null_mut(), 0);
        let mut list = [0u8; 4096];
        let length = call(0x1031, list.as_mut_ptr(), list.len());
        if length < 0 {
            return Err("KernelPatch LIST failed".into());
        }
        let list = ctext(&list)?;
        // Pinned Next returns the copied buffer extent, not the string length.
        if length != 4096 {
            return Err("KernelPatch LIST copy was incomplete".into());
        }
        let after = call(0x1030, std::ptr::null_mut(), 0);
        Ok(Inventory {
            runtime_present: true,
            driver_unrecognized: false,
            vpnhide_loaded: contains(count, after, list)?,
        })
    }
    pub(super) fn probe(include_next: bool) -> Result<Inventory> {
        if unsafe { libc::geteuid() } != 0 {
            return Err("root required".into());
        }
        let suki = suki()?;
        if !include_next {
            return Ok(suki);
        }
        let next = next()?;
        Ok(Inventory {
            runtime_present: suki.runtime_present || next.runtime_present,
            driver_unrecognized: suki.driver_unrecognized,
            vpnhide_loaded: suki.vpnhide_loaded || next.vpnhide_loaded,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::contains;
    #[test]
    fn enumeration_requires_stable_counts_and_complete_distinct_names() {
        assert!(!contains(0, 0, b"").unwrap());
        assert!(contains(2, 2, b"other\nvpnhide\n").unwrap());
        assert!(!contains(1, 1, b"vpnhide_other\n").unwrap());
        for (before, after, list) in [
            (1, 1, b"".as_slice()),
            (-1, -1, b""),
            (1, 2, b"vpnhide"),
            (2, 2, b"vpnhide vpnhide"),
            (1, 1, b"error: denied"),
            (129, 129, b"vpnhide"),
        ] {
            assert!(contains(before, after, list).is_err());
        }
    }
}
