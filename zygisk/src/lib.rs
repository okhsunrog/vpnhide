//! vpnhide-zygisk — a Zygisk (NeoZygisk) module that hides an active
//! Android VPN from selected apps by hooking the libc network-introspection
//! syscalls that the apps use to detect `tun0`/`wg0`/etc.
//!
//! ## Zygisk module lifecycle (where things actually run)
//!
//! This is the part that's easy to get wrong on the first read, so it's
//! spelled out here. Sources verified against:
//!
//!   * Magisk upstream `api.hpp` (v2):
//!     <https://github.com/topjohnwu/Magisk/blob/06531f6d06a73b4770762964e41201b9f157923b/native/jni/zygisk/api.hpp>
//!     — explicitly: _"modules will only be loaded after zygote has forked
//!     the child process. THIS MEANS ALL OF YOUR CODE RUNS IN THE
//!     APP/SYSTEM SERVER PROCESS, NOT THE ZYGOTE DAEMON!"_
//!   * `zygisk-api-rs` trait docs (`api/mod.rs:26-27`): _"This method gets
//!     called as soon as the Zygisk module gets loaded into the target
//!     process"_.
//!   * NeoZygisk loader `module.cpp::run_modules_pre()`: `DlopenMem(...)`
//!     then `m.onLoad(env)` — both inside the `fork_pre`-child branch.
//!
//! Concrete sequence, per app launch:
//!
//! 1. Zygote receives a request to spawn an app.
//! 2. Zygote calls `fork()`. Two processes now exist; the parent (zygote)
//!    returns to its event loop. Everything below runs in the **child**.
//! 3. NeoZygisk's loader `dlopen`s our `arm64-v8a.so` from a memfd in the
//!    child. This is when our static initialisers run and our
//!    `module_entry` symbol gets resolved.
//! 4. **`on_load`** — first callback we get. Runs in the freshly-forked,
//!    not-yet-specialised child. We have root privileges here (zygote
//!    privileges, not yet dropped). Only process-local logging is initialized
//!    here; module-directory and companion APIs belong to pre-specialization.
//! 5. **`pre_app_specialize`** — last call before the kernel transitions
//!    the process to the app's UID and SELinux context. `args.uid` holds the
//!    UID this fork will become; we match it against the config's target UIDs
//!    to decide whether to install hooks. Read the policy through the public
//!    `get_module_dir()` API here, before SELinux specialization. For non-targets we set
//!    `DlCloseModuleLibrary`.
//! 6. The kernel/zygote applies app specialisation: setuid to the app's
//!    UID, switch SELinux context, install seccomp filter, drop caps.
//! 7. **`post_app_specialize`** — runs as the app, before the app's
//!    `main()` / `ContentProvider.onCreate()`. Native libs from the APK
//!    haven't loaded yet either; that's why we install inline hooks
//!    on `libc.so` itself instead of PLT-hooking each caller.
//! 8. NeoZygisk `dlclose`s our `.so` from this child if we set
//!    `DlCloseModuleLibrary` in step 5; otherwise the .so stays mapped
//!    until the app exits.
//!
//! ## Implications for state (the easy-to-miss part)
//!
//! Because the `.so` is `dlopen`ed afresh in every child, **every Rust
//! `static` is reset to its initial state on every app launch**. Concretely:
//!
//!   * `static CACHED_CONFIG: OnceLock<…>` re-initialises in every
//!     forked child. `targets.txt` (a `vpnhide 2 config` snapshot) is read on
//!     every app launch — so a force-stop + restart of a target app picks up
//!     edits to the file immediately. There is no zygote-side cache to
//!     invalidate; live-reload is automatic by virtue of the lifecycle.
//!   * Saved-original libc pointers (`REAL_IOCTL` etc.) are also fresh
//!     per child, which is fine because we only ever set them inside
//!     `install_hooks()` from `post_app_specialize`.
//!   * No cross-app state can ever leak through Rust statics. Anything
//!     persistent must live on disk.
//!
//! Mental shortcut: think of the `.so` as if it were freshly compiled
//! and loaded into a brand-new process every time an app launches —
//! because that's literally what happens.
//!
//! ## Module metadata
//!
//! The KernelSU module install script places this shared library at
//! `/data/adb/modules/vpnhide_zygisk/zygisk/arm64-v8a.so`. NeoZygisk
//! injects it into every forked app process; the `pre_app_specialize`
//! filter ensures we only actually do work for targeted apps.

mod companion;
mod filesystem;
mod filter;
mod generated;
mod hooks;
mod shadowhook;

use core::ffi::{CStr, c_void};
use core::ptr;
use std::fs;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Once, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use android_logger::Config;
use log::{LevelFilter, debug, error, info};
use vpnhide_protocol as protocol;
use vpnhide_protocol::hook_ids::{Hook, ZYGISK_HOOK_MASK};
use zygisk_api::api::ZygiskApi;
use zygisk_api::api::v2::{AppSpecializeArgs, ServerSpecializeArgs, V2, ZygiskOption};
use zygisk_api::jni::{JNIEnv, objects::JString};
use zygisk_api::{ZygiskModule, register_companion, register_module};

use crate::filesystem::{
    hooked_access, hooked_faccessat, hooked_fstat, hooked_fstat64, hooked_fstatat,
    hooked_fstatat64, hooked_getdents64, hooked_lstat, hooked_lstat64, hooked_open, hooked_open_2,
    hooked_open64, hooked_openat_2, hooked_openat64, hooked_readdir, hooked_readdir64,
    hooked_readlink, hooked_readlink_chk, hooked_readlinkat, hooked_readlinkat_chk, hooked_stat,
    hooked_stat64, set_real_access_ptr, set_real_faccessat_ptr, set_real_fstat_ptr,
    set_real_fstat64_ptr, set_real_fstatat_ptr, set_real_fstatat64_ptr, set_real_getdents64_ptr,
    set_real_lstat_ptr, set_real_lstat64_ptr, set_real_open_2_ptr, set_real_open_ptr,
    set_real_open64_ptr, set_real_openat_2_ptr, set_real_openat64_ptr, set_real_readdir_ptr,
    set_real_readdir64_ptr, set_real_readlink_chk_ptr, set_real_readlink_ptr,
    set_real_readlinkat_chk_ptr, set_real_readlinkat_ptr, set_real_stat_ptr, set_real_stat64_ptr,
};
use crate::hooks::{
    hooked_getifaddrs, hooked_ioctl, hooked_openat, hooked_recv, hooked_recvfrom,
    hooked_recvfrom_chk, hooked_recvmsg, hooked_setsockopt, set_active_hookmask,
    set_real_getifaddrs_ptr, set_real_ioctl_ptr, set_real_openat_ptr, set_real_recv_ptr,
    set_real_recvfrom_chk_ptr, set_real_recvfrom_ptr, set_real_recvmsg_ptr,
    set_real_setsockopt_ptr,
};

mod policy_file;

const LOG_TAG: &str = "vpnhide-zygisk";
const APP_PACKAGE: &str = "dev.okhsunrog.vpnhide";
const APP_STATUS_FILE: &str = "/data/user/0/dev.okhsunrog.vpnhide/files/vpnhide_zygisk_active";
/// Initialize `android_logger` exactly once. Cheap to call from every
/// forked process — subsequent calls are no-ops. The compile-time log
/// filter is controlled by the `log` crate's `release_max_level_*`
/// Cargo feature (see our `Cargo.toml`); anything below that level is
/// monomorphized away to a no-op. Runtime level is then narrowed by
/// [set_log_level] so the user's toggle silences logcat.
fn init_logger() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        android_logger::init_once(
            Config::default()
                .with_tag(LOG_TAG)
                .with_max_level(LevelFilter::Trace),
        );
    });
}

/// Narrow the global `log` filter to the user's debug-logging choice. The flag
/// is now folded into the config snapshot (`debug` line, §4.3) rather than a
/// separate file — pre-specialization reads it from the same `targets.txt` as the
/// target UIDs from. Errors stay on even when disabled: the handful of
/// `error!` calls (hook-install failures, status-file write failures) fire at
/// most once per process and are the only signal we have if things go wrong.
/// Same principle as HookLog.e on the Kotlin side.
fn set_log_level(enabled: bool) {
    let level = if enabled {
        LevelFilter::Trace
    } else {
        LevelFilter::Error
    };
    log::set_max_level(level);
}

/// The module struct. Held as a `Default` singleton by the
/// `register_module!` macro.
#[derive(Default)]
pub struct VpnHide {
    /// Set by `preAppSpecialize` if the forked process is a target we want
    /// to hook. Carries only Zygisk-owned hook bits and is read by
    /// `postAppSpecialize`. Accessed single-threaded (Zygisk calls pre/post
    /// sequentially on the zygote main thread).
    target_hookmask: AtomicU32,
    /// True only when the currently specializing app is the VPN Hide app
    /// itself, so we can write a heartbeat the dashboard can trust.
    report_status: AtomicBool,
}

/// The parsed control config this module acts on, cached once per process via
/// Zygisk's module dir fd.
///
/// **Lifetime is per app launch, not per zygote boot.** The `.so` is
/// `dlopen`ed fresh in every forked child, so this `OnceLock` starts empty and
/// gets initialised by `pre_app_specialize` on every app launch. That means edits to
/// `targets.txt` are picked up on the next force-stop + restart — no zygote
/// restart, no reboot needed. See the lifecycle block at the top of this file.
///
/// `targets` carries one Zygisk-owned hook mask per target UID (protocol §4.3 —
/// UID is the key on every channel, including Zygisk); `debug` is the folded
/// debug flag.
#[derive(Default)]
struct ZygiskConfig {
    targets: Vec<protocol::Target>,
    debug: bool,
    authorization_generation: Option<u64>,
    policy_sha256: Option<[u8; 32]>,
}

static CACHED_CONFIG: OnceLock<ZygiskConfig> = OnceLock::new();

/// Read the current-boot bundled authorization or explicit legacy policy via the module
/// directory fd Zygisk provides. This fd is opened by Zygisk with root
/// privileges, bypassing the SELinux restrictions that block direct file
/// access on Magisk. A missing/unreadable/invalid file fails closed: no
/// targets, logging off.
fn load_config_from_dir_fd(dir_fd: RawFd) -> ZygiskConfig {
    let empty = ZygiskConfig {
        targets: Vec::new(),
        debug: false,
        authorization_generation: None,
        policy_sha256: None,
    };
    match policy_file::read_snapshot(dir_fd) {
        Some(snapshot) => ZygiskConfig {
            authorization_generation: snapshot.authorization.as_ref().map(|a| a.generation),
            policy_sha256: snapshot.authorization.as_ref().map(|a| {
                use sha2::{Digest, Sha256};
                Sha256::digest(a.wire.as_bytes()).into()
            }),
            targets: snapshot
                .config
                .targets
                .iter()
                .filter_map(|t| {
                    let hookmask = t.hookmask & ZYGISK_HOOK_MASK;
                    (hookmask != 0).then_some(protocol::Target {
                        uid: t.uid,
                        hookmask,
                    })
                })
                .collect(),
            debug: snapshot.config.debug.unwrap_or(false),
        },
        None => {
            // Rejected whole — bad/missing header, or not the exact control
            // version this build implements (§3 version fuse). Fail closed.
            log::warn!("policy missing, incompatible or unauthorized; ignoring");
            empty
        }
    }
}

impl ZygiskModule for VpnHide {
    type Api = V2;

    fn on_load(&self, _api: ZygiskApi<'_, V2>, _env: JNIEnv<'_>) {
        init_logger();
        // Loading the config happens before we know the user's logging choice.
        // Start from the stealth-safe level so missing/invalid config cannot
        // emit warnings merely because this process loaded the module.
        set_log_level(false);
    }

    fn pre_app_specialize<'a>(
        &self,
        mut api: ZygiskApi<'a, V2>,
        env: JNIEnv<'a>,
        args: &'a mut AppSpecializeArgs<'_>,
    ) {
        // Zygisksu returns a raw fd to /data/adb/modules/<id> that we own.
        // Wrap it in OwnedFd so the drop at the end of this function closes
        // it before this app's code starts running. We are already in the
        // forked child here (see the lifecycle block at the top of this
        // file), so the fd would otherwise be visible to:
        //   1. The app itself reading /proc/self/fd — anti-tamper SDKs
        //      (e.g. Ozon's) scan for fds pointing inside /data/adb and
        //      refuse to run.
        //   2. Any sub-process the app spawns via fork()/Runtime.exec() —
        //      child inherits our open fd unless we close it here.
        // Either way the fd needs to die before pre_app_specialize returns.
        let raw_dir_fd = api.get_module_dir();
        let dir_fd = (raw_dir_fd >= 0).then(|| {
            // SAFETY: a non-negative fd returned by get_module_dir is owned by
            // this module callback and must be closed after reading the config.
            unsafe { OwnedFd::from_raw_fd(raw_dir_fd) }
        });
        if dir_fd.is_none() {
            error!("Zygisk did not provide a valid module directory fd");
        }
        let cfg = CACHED_CONFIG.get_or_init(|| {
            dir_fd
                .as_ref()
                .map_or_else(ZygiskConfig::default, |dir_fd| {
                    load_config_from_dir_fd(dir_fd.as_raw_fd())
                })
        });
        // Debug is folded into the config snapshot now (§4.3); apply it before
        // anything below logs. Default Off ⇒ silence on a fresh/empty install.
        set_log_level(cfg.debug);
        debug!(
            "pre_app_specialize: {} zygisk targets cached, debug={}",
            cfg.targets.len(),
            cfg.debug
        );
        // UID is the targeting key (protocol §4.3). args.uid already holds the
        // UID this child will become, and one UID covers every process of a
        // multi-process app — so no package/sub-process name matching needed.
        let Ok(uid) = u32::try_from(*args.uid) else {
            self.retire_specialization(|| mark_cleanup(&mut api));
            return;
        };
        // nice_name is still read, but only to recognise the VPN Hide app
        // itself for the status heartbeat — an identity check, not targeting.
        let package = read_jstring(&env, args.nice_name);
        let hookmask = target_hookmask(uid);
        if let Some(directory) = &dir_fd
            && (package.as_deref() == Some(vpnhide_loader_ipc::WORKER_PROCESS)
                || (cfg.authorization_generation.is_some() && hookmask != 0))
        {
            let _ = companion::report(
                &mut api,
                directory,
                uid,
                package.clone().unwrap_or_default(),
                cfg.authorization_generation,
                cfg.policy_sha256,
            );
        }
        // No privileged directory, image or companion descriptor survives.
        drop(dir_fd);
        if hookmask != 0 {
            info!("pre_app_specialize: targeting uid {uid} hooks=0x{hookmask:x}");
            self.target_hookmask.store(hookmask, Ordering::Relaxed);
            self.report_status
                .store(package.as_deref() == Some(APP_PACKAGE), Ordering::Relaxed);
        } else {
            self.retire_specialization(|| mark_cleanup(&mut api));
        }
    }

    fn post_app_specialize<'a>(
        &self,
        _api: ZygiskApi<'a, V2>,
        _env: JNIEnv<'a>,
        _args: &'a AppSpecializeArgs<'_>,
    ) {
        let hookmask = self.target_hookmask.load(Ordering::Relaxed);
        if hookmask == 0 {
            return;
        }
        match install_hooks(hookmask) {
            Ok(report) => {
                info!(
                    "selected libc hooks installed (requested=0x{:x} installed=0x{:x})",
                    report.requested_mask, report.installed_mask,
                );
                if self.report_status.load(Ordering::Relaxed) {
                    write_status_file(&report);
                }
                // Erase shadowhook's fingerprints from /proc/self/maps
                // before any anti-tamper SDK gets a chance to scan
                // them via raw syscalls.
                scrub_shadowhook_maps();
            }
            Err(err) => error!("install_hooks failed: {err}"),
        }
    }

    fn pre_server_specialize<'a>(
        &self,
        mut api: ZygiskApi<'a, V2>,
        _env: JNIEnv<'a>,
        _args: &'a mut ServerSpecializeArgs<'_>,
    ) {
        // Native app hooks never run in system_server. Its Java hooks are
        // owned by LSPosed; retaining this unrelated .so serves no purpose.
        self.retire_specialization(|| mark_cleanup(&mut api));
    }
}

impl VpnHide {
    fn retire_specialization(&self, unload: impl FnOnce()) {
        self.target_hookmask.store(0, Ordering::Relaxed);
        self.report_status.store(false, Ordering::Relaxed);
        unload();
    }
}

fn write_status_file(report: &HookInstallReport) {
    let boot_id = match fs::read_to_string("/proc/sys/kernel/random/boot_id") {
        Ok(v) => v.trim().to_string(),
        Err(err) => {
            error!("failed to read boot_id: {err}");
            return;
        }
    };
    let timestamp = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(v) => v.as_secs(),
        Err(err) => {
            error!("failed to get timestamp: {err}");
            return;
        }
    };
    let filesystem_error = report
        .filesystem_error
        .as_deref()
        .unwrap_or_default()
        .replace(['\n', '\r'], " ");
    let generation = CACHED_CONFIG
        .get()
        .and_then(|cfg| cfg.authorization_generation)
        .map(|generation| generation.to_string())
        .unwrap_or_default();
    let content = format!(
        "authorization_generation={generation}\nversion={}\nboot_id={}\npid={}\ntimestamp={}\nrequested_hooks={:x}\ninstalled_hooks={:x}\nfilesystem_error={}\n",
        env!("CARGO_PKG_VERSION"),
        boot_id,
        process::id(),
        timestamp,
        report.requested_mask,
        report.installed_mask,
        filesystem_error,
    );
    if let Some(parent) = Path::new(APP_STATUS_FILE).parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        error!("failed to create status dir {}: {err}", parent.display());
        return;
    }
    match fs::write(APP_STATUS_FILE, content) {
        Ok(()) => info!("wrote zygisk status heartbeat to {APP_STATUS_FILE}"),
        Err(err) => error!("failed to write status heartbeat: {err}"),
    }
}

/// Tell Zygisk to `dlclose` our .so once the current callback returns.
/// Saves memory in every process where we don't actually hook anything.
fn mark_cleanup(api: &mut ZygiskApi<'_, V2>) {
    api.set_option(ZygiskOption::DlCloseModuleLibrary);
}

struct HookDesc {
    sym: &'static CStr,
    hook_id: Hook,
    replacement: *mut c_void,
    store_orig: fn(*const ()),
}

// Some bionic builds export the same implementation under both names.
// Shadowhook in unique mode rejects a second registration at the same
// address. Only coalesce a known ABI spelling of an earlier, installed entry.
fn installed_alias<'a>(
    name: &CStr,
    mut installed: impl Iterator<Item = &'a CStr>,
    resolve: impl Fn(&CStr) -> *mut c_void,
) -> bool {
    let Some(base) = name.to_bytes().strip_suffix(b"64") else {
        return false;
    };
    let Some(original) = installed.find(|symbol| symbol.to_bytes() == base) else {
        return false;
    };
    let address = resolve(original);
    !address.is_null() && address == resolve(name)
}

#[derive(Debug)]
struct HookInstallReport {
    requested_mask: u32,
    installed_mask: u32,
    filesystem_error: Option<String>,
}

/// Install selected inline hooks on `libc.so` via ByteDance shadowhook.
///
///   * `ioctl` — catches `SIOCGIFNAME` / `SIOCGIFFLAGS` interface
///     probes from native code.
///   * `getifaddrs` — catches the higher-level interface enumeration
///     API used by `NetworkInterface.getNetworkInterfaces()`
///     inside libcore, by the Dart VM's
///     `NetworkInterface.list()`, and by anything in C/C++
///     that calls `getifaddrs()` directly.
///   * `setsockopt` — denies libc-routed `SO_BINDTODEVICE` /
///     `SO_BINDTOIFINDEX` attempts for VPN interfaces before the syscall.
///   * `openat` — intercepts opens of `/proc/net/{route,ipv6_route,
///     if_inet6,tcp,tcp6}`; returns a `memfd` with VPN
///     entries stripped out.
///   * `recvmsg` / `recv` / `recvfrom` / `__recvfrom_chk` — filter netlink
///     `RTM_NEWADDR` / `RTM_NEWLINK` dump responses, removing VPN interface
///     entries.
///
/// This replaces the earlier PLT-hook approach. PLT hooks can only patch
/// callers that are already mapped at `post_app_specialize` time — which
/// excludes `libflutter.so`/`libapp.so` and any other library loaded later
/// via `dlopen`. Inline-hooking libc's entry points themselves catches
/// every caller regardless of load order.
fn install_hooks(hookmask: u32) -> Result<HookInstallReport, String> {
    shadowhook::init_once().map_err(|rc| format!("shadowhook_init: rc={rc}"))?;

    // Every libc symbol the Zygisk backend can hook, in install order (we roll
    // back LIFO on failure). Each row is gated by its per-hook bit in
    // `hookmask`; adding a hook is one row here plus a `saved_original!` block
    // and a `hooked_*` fn — no parallel match arms to keep in sync.
    //
    // recv is hooked directly because bionic's `recv()` tail-calls recvfrom via
    // a bare `b` branch — patching recvfrom's prologue would break recv. recv
    // itself is 12 bytes (3 instructions), safe for island-mode hooking.
    // recvfrom + __recvfrom_chk catch FORTIFY'd / direct callers that never
    // touch the `recv` symbol (issue #86 native route dump).
    let base_table = [
        HookDesc {
            sym: c"ioctl",
            hook_id: Hook::ZygiskIoctl,
            replacement: hooked_ioctl as *mut _,
            store_orig: set_real_ioctl_ptr,
        },
        HookDesc {
            sym: c"getifaddrs",
            hook_id: Hook::ZygiskGetifaddrs,
            replacement: hooked_getifaddrs as *mut _,
            store_orig: set_real_getifaddrs_ptr,
        },
        HookDesc {
            sym: c"setsockopt",
            hook_id: Hook::ZygiskSetsockopt,
            replacement: hooked_setsockopt as *mut _,
            store_orig: set_real_setsockopt_ptr,
        },
        HookDesc {
            sym: c"recvmsg",
            hook_id: Hook::ZygiskRecvmsg,
            replacement: hooked_recvmsg as *mut _,
            store_orig: set_real_recvmsg_ptr,
        },
        HookDesc {
            sym: c"recv",
            hook_id: Hook::ZygiskRecv,
            replacement: hooked_recv as *mut _,
            store_orig: set_real_recv_ptr,
        },
        HookDesc {
            sym: c"recvfrom",
            hook_id: Hook::ZygiskRecvfrom,
            replacement: hooked_recvfrom as *mut _,
            store_orig: set_real_recvfrom_ptr,
        },
        HookDesc {
            sym: c"__recvfrom_chk",
            hook_id: Hook::ZygiskRecvfromChk,
            replacement: hooked_recvfrom_chk as *mut _,
            store_orig: set_real_recvfrom_chk_ptr,
        },
    ];

    let mut base_stubs: Vec<*mut c_void> = Vec::with_capacity(base_table.len() + 1);
    for desc in base_table {
        if !zygisk_hook_enabled(hookmask, desc.hook_id) {
            continue;
        }
        match hook_libc_sym(desc.sym, desc.replacement, desc.store_orig) {
            Ok(stub) => base_stubs.push(stub),
            Err(err) => {
                // Roll back any hooks already installed before this
                // one failed — better to be fully off than to leave
                // the process with a torn hook plan that filters
                // some libc paths but not others.
                rollback_hooks(&mut base_stubs);
                return Err(err);
            }
        }
    }

    let proc_open_requested = zygisk_hook_enabled(hookmask, Hook::ZygiskOpenat);
    let filesystem_requested = zygisk_hook_enabled(hookmask, Hook::FilesystemIfacePaths);
    let mut shared_openat_stub = None;
    let mut filesystem_error = None;
    if proc_open_requested || filesystem_requested {
        match hook_libc_sym(c"openat", hooked_openat as *mut _, set_real_openat_ptr) {
            Ok(stub) => shared_openat_stub = Some(stub),
            Err(err) if proc_open_requested => {
                rollback_hooks(&mut base_stubs);
                return Err(err);
            }
            Err(err) => filesystem_error = Some(err),
        }
    }

    let filesystem_table = [
        HookDesc {
            sym: c"open",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_open as *mut _,
            store_orig: set_real_open_ptr,
        },
        HookDesc {
            sym: c"open64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_open64 as *mut _,
            store_orig: set_real_open64_ptr,
        },
        HookDesc {
            sym: c"openat64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_openat64 as *mut _,
            store_orig: set_real_openat64_ptr,
        },
        HookDesc {
            sym: c"__open_2",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_open_2 as *mut _,
            store_orig: set_real_open_2_ptr,
        },
        HookDesc {
            sym: c"__openat_2",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_openat_2 as *mut _,
            store_orig: set_real_openat_2_ptr,
        },
        HookDesc {
            sym: c"access",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_access as *mut _,
            store_orig: set_real_access_ptr,
        },
        HookDesc {
            sym: c"faccessat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_faccessat as *mut _,
            store_orig: set_real_faccessat_ptr,
        },
        HookDesc {
            sym: c"stat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_stat as *mut _,
            store_orig: set_real_stat_ptr,
        },
        HookDesc {
            sym: c"stat64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_stat64 as *mut _,
            store_orig: set_real_stat64_ptr,
        },
        HookDesc {
            sym: c"lstat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_lstat as *mut _,
            store_orig: set_real_lstat_ptr,
        },
        HookDesc {
            sym: c"lstat64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_lstat64 as *mut _,
            store_orig: set_real_lstat64_ptr,
        },
        HookDesc {
            sym: c"fstat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_fstat as *mut _,
            store_orig: set_real_fstat_ptr,
        },
        HookDesc {
            sym: c"fstat64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_fstat64 as *mut _,
            store_orig: set_real_fstat64_ptr,
        },
        HookDesc {
            sym: c"fstatat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_fstatat as *mut _,
            store_orig: set_real_fstatat_ptr,
        },
        HookDesc {
            sym: c"fstatat64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_fstatat64 as *mut _,
            store_orig: set_real_fstatat64_ptr,
        },
        HookDesc {
            sym: c"readlink",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readlink as *mut _,
            store_orig: set_real_readlink_ptr,
        },
        HookDesc {
            sym: c"readlinkat",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readlinkat as *mut _,
            store_orig: set_real_readlinkat_ptr,
        },
        HookDesc {
            sym: c"__readlink_chk",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readlink_chk as *mut _,
            store_orig: set_real_readlink_chk_ptr,
        },
        HookDesc {
            sym: c"__readlinkat_chk",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readlinkat_chk as *mut _,
            store_orig: set_real_readlinkat_chk_ptr,
        },
        HookDesc {
            sym: c"readdir",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readdir as *mut _,
            store_orig: set_real_readdir_ptr,
        },
        HookDesc {
            sym: c"readdir64",
            hook_id: Hook::FilesystemIfacePaths,
            replacement: hooked_readdir64 as *mut _,
            store_orig: set_real_readdir64_ptr,
        },
    ];

    let mut filesystem_stubs = Vec::with_capacity(filesystem_table.len());
    if filesystem_requested && filesystem_error.is_none() {
        // Resolve only in the already loaded libc. A missing symbol still
        // follows normal registration and rollback, including on 32-bit.
        // SAFETY: static, NUL-terminated library name and a read-only lookup.
        let library =
            unsafe { libc::dlopen(c"libc.so".as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD) };
        for (index, desc) in filesystem_table.iter().enumerate() {
            let previous = std::iter::once(c"openat")
                .chain(filesystem_table[..index].iter().map(|entry| entry.sym));
            if !library.is_null()
                && installed_alias(desc.sym, previous, |symbol| {
                    // SAFETY: the handle stays open for this loop and all names are static.
                    unsafe { libc::dlsym(library, symbol.as_ptr()) }
                })
            {
                continue;
            }
            match hook_libc_sym(desc.sym, desc.replacement, desc.store_orig) {
                Ok(stub) => filesystem_stubs.push(stub),
                Err(err) => {
                    rollback_hooks(&mut filesystem_stubs);
                    if !proc_open_requested && let Some(stub) = shared_openat_stub.take() {
                        rollback_hook(stub);
                    }
                    filesystem_error = Some(err);
                    break;
                }
            }
        }
        if !library.is_null() {
            // SAFETY: release exactly the reference acquired by dlopen above.
            unsafe { libc::dlclose(library) };
        }
        // getdents64 is a best-effort addition on top of readdir*: some bionic
        // versions do not export it as a dynamic symbol, and its absence must NOT
        // tear down the whole filesystem feature (readdir/open/stat still hide the
        // paths). So hook it outside the fatal loop and ignore a resolution failure.
        if filesystem_error.is_none()
            && let Ok(stub) = hook_libc_sym(
                c"getdents64",
                hooked_getdents64 as *mut _,
                set_real_getdents64_ptr,
            )
        {
            filesystem_stubs.push(stub);
        }
    }

    let mut installed_mask = hookmask & ZYGISK_HOOK_MASK & !Hook::FilesystemIfacePaths.bit();
    if filesystem_requested && filesystem_error.is_none() {
        installed_mask |= Hook::FilesystemIfacePaths.bit();
    }
    set_active_hookmask(installed_mask);
    Ok(HookInstallReport {
        requested_mask: hookmask & ZYGISK_HOOK_MASK,
        installed_mask,
        filesystem_error,
    })
}

fn rollback_hook(stub: *mut c_void) {
    let rc = unsafe { shadowhook::unhook(stub) };
    if rc != 0 {
        error!("install_hooks rollback: shadowhook_unhook rc={rc}");
    }
}

fn rollback_hooks(stubs: &mut Vec<*mut c_void>) {
    for stub in stubs.drain(..).rev() {
        rollback_hook(stub);
    }
}

/// Install a single inline hook on a libc symbol and stash the
/// original trampoline via `store_orig`. Returns the shadowhook stub
/// pointer on success — caller keeps it for the partial-install
/// rollback in `install_hooks`.
fn hook_libc_sym(
    sym: &CStr,
    new_fn: *mut c_void,
    store_orig: fn(*const ()),
) -> Result<*mut c_void, String> {
    let mut orig: *mut c_void = ptr::null_mut();
    // SAFETY: `new_fn` has an ABI-compatible signature with the target
    // libc symbol; `&mut orig` is a valid writable pointer.
    let stub = unsafe { shadowhook::hook_sym(c"libc.so", sym, new_fn, &mut orig) };
    if stub.is_null() {
        return Err(format!(
            "shadowhook_hook_sym_name(libc.so, {}) returned null",
            sym.to_string_lossy()
        ));
    }
    if orig.is_null() {
        rollback_hook(stub);
        return Err(format!(
            "shadowhook returned null trampoline for libc.so!{}",
            sym.to_string_lossy()
        ));
    }
    store_orig(orig as *const ());
    Ok(stub)
}

// ============================================================================
//  Anti-detection: scrub shadowhook fingerprints from /proc/self/maps
// ============================================================================

/// After shadowhook installs inline hooks it leaves two named anonymous
/// memory regions visible in `/proc/self/maps`:
///
///   - `[anon:shadowhook-island]`  — trampoline island
///   - `[anon:shadowhook-enter]`   — hook entry stubs
///
/// Some anti-tamper SDKs read `/proc/self/maps` via raw `svc #0`
/// syscalls — completely bypassing any libc hook we could place — and
/// scan for known hooking framework names. If they see "shadowhook"
/// they abort the process.
///
/// Fix: rename those regions to an empty string via `prctl(PR_SET_VMA,
/// PR_SET_VMA_ANON_NAME, ...)`. The kernel updates the name in its VMA
/// metadata, so subsequent reads of `/proc/self/maps` (via any path,
/// including raw syscalls) will show a plain `[anon:]` entry,
/// indistinguishable from the hundreds of other anonymous mappings in
/// any Android process.
///
/// Must be called immediately after `install_hooks()` — before the app's
/// ContentProviders are initialized.
fn scrub_shadowhook_maps() {
    let names_to_scrub: &[&str] = &["shadowhook-island", "shadowhook-enter"];
    // Use raw open to bypass our own hooked_openat — /proc/self/maps is
    // not in the filter list today, but a future addition would silently
    // break this function.
    let maps = {
        let fd = unsafe {
            libc::open(
                c"/proc/self/maps".as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            log::warn!("scrub_shadowhook_maps: can't open /proc/self/maps");
            return;
        }
        let mut file = unsafe { fs::File::from_raw_fd(fd) };
        let mut buf = String::new();
        if file.read_to_string(&mut buf).is_err() {
            log::warn!("scrub_shadowhook_maps: can't read /proc/self/maps");
            return;
        }
        buf
    };

    for line in maps.lines() {
        // Format: "start-end perms offset dev inode  pathname"
        // For named anon regions: "7ff152000-7ff153000 ... [anon:shadowhook-island]"
        let should_scrub = names_to_scrub
            .iter()
            .any(|name| line.contains(&format!("[anon:{name}]")));
        if !should_scrub {
            continue;
        }

        // Parse the start-end addresses from the first column.
        let Some(range) = line.split_whitespace().next() else {
            continue;
        };
        let Some((start_hex, end_hex)) = range.split_once('-') else {
            continue;
        };
        let Ok(start) = usize::from_str_radix(start_hex, 16) else {
            continue;
        };
        let Ok(end) = usize::from_str_radix(end_hex, 16) else {
            continue;
        };
        let len = end.saturating_sub(start);
        if len == 0 {
            continue;
        }

        // PR_SET_VMA = 0x53564d41, PR_SET_VMA_ANON_NAME = 0
        // prctl(PR_SET_VMA, PR_SET_VMA_ANON_NAME, addr, len, name)
        // Setting name to an empty C string "" makes the region show as
        // plain "[anon:]" in maps.
        let rc = unsafe {
            libc::prctl(
                0x53564d41_u32 as libc::c_int, // PR_SET_VMA
                0,                             // PR_SET_VMA_ANON_NAME
                start,
                len,
                c"".as_ptr(),
            )
        };
        if rc == 0 {
            debug!("scrubbed anon region at {start_hex}-{end_hex}");
        } else {
            log::warn!(
                "prctl(PR_SET_VMA_ANON_NAME) failed for {start_hex}-{end_hex}: errno={}",
                io::Error::last_os_error()
            );
        }
    }
}

/// Return this UID's Zygisk-owned hook mask, or zero if it is not targeted.
/// Protocol §4.3 uses UID as the key on every channel, including Zygisk.
///
/// Called from `pre_app_specialize`, which runs on the zygote side BEFORE the
/// uid drop, so `args.uid` already holds the UID this child will become. One
/// UID covers every process of a multi-process app, so this needs no
/// sub-process name handling (the old package-name path did).
#[inline(never)]
fn target_hookmask(uid: u32) -> u32 {
    CACHED_CONFIG
        .get()
        .map_or(0, |cfg| hookmask_for_uid(&cfg.targets, uid))
}

fn hookmask_for_uid(targets: &[protocol::Target], uid: u32) -> u32 {
    targets
        .binary_search_by_key(&uid, |target| target.uid)
        .map_or(0, |index| targets[index].hookmask)
}

#[cfg(test)]
mod target_lookup_tests {
    use super::*;

    #[test]
    fn finds_hookmask_in_sorted_targets() {
        let targets = [
            protocol::Target {
                uid: 10_001,
                hookmask: 0x1,
            },
            protocol::Target {
                uid: 10_100,
                hookmask: 0x2,
            },
            protocol::Target {
                uid: 19_999,
                hookmask: 0x4,
            },
        ];

        assert_eq!(hookmask_for_uid(&targets, 10_001), 0x1);
        assert_eq!(hookmask_for_uid(&targets, 10_100), 0x2);
        assert_eq!(hookmask_for_uid(&targets, 19_999), 0x4);
        assert_eq!(hookmask_for_uid(&targets, 10_000), 0);
        assert_eq!(hookmask_for_uid(&targets, 10_101), 0);
        assert_eq!(hookmask_for_uid(&[], 10_001), 0);
    }
}

#[cfg(test)]
mod symbol_tests {
    use super::*;

    #[test]
    fn only_an_already_registered_matching_abi_alias_can_share_an_entry() {
        let address = ptr::dangling_mut::<u8>().cast::<c_void>();
        let other = ptr::dangling_mut::<u64>().cast::<c_void>();
        let same = |_: &CStr| address;
        for (base, alias) in [
            (c"open", c"open64"),
            (c"openat", c"openat64"),
            (c"stat", c"stat64"),
            (c"fstat", c"fstat64"),
            (c"lstat", c"lstat64"),
            (c"fstatat", c"fstatat64"),
            (c"readdir", c"readdir64"),
        ] {
            assert!(installed_alias(alias, [base].into_iter(), same));
            assert!(!installed_alias(alias, [base].into_iter(), |s| {
                if s == base { address } else { other }
            }));
            assert!(!installed_alias(alias, [base].into_iter(), |_| {
                ptr::null_mut()
            }));
            assert!(!installed_alias(alias, [base].into_iter(), |s| {
                if s == base { address } else { ptr::null_mut() }
            }));
            assert!(!installed_alias(alias, [c"other"].into_iter(), same));
        }
        assert!(!installed_alias(c"open", [c"openat"].into_iter(), same));
    }
}

fn zygisk_hook_enabled(hookmask: u32, hook: Hook) -> bool {
    hookmask & hook.bit() != 0
}

/// Decode a `JString` (as stored in `AppSpecializeArgs::nice_name`) into
/// an owned Rust `String`. Returns None on any failure.
fn read_jstring<'a>(env: &JNIEnv<'a>, jstr: &JString<'a>) -> Option<String> {
    if jstr.is_null() {
        return None;
    }
    let mut env_clone = unsafe { env.unsafe_clone() };
    env_clone
        .get_string(jstr)
        .ok()
        .and_then(|s| s.to_str().ok().map(str::to_owned))
}

register_module!(VpnHide);

// Empty companion — declared so we don't have to recompile the .so if we
// ever want to add a root-privileged helper later.
register_companion!(companion::entry);

#[cfg(test)]
mod retirement_tests {
    use super::*;
    #[test]
    fn outside_app_scope_clears_hook_and_heartbeat_state_before_unload_request() {
        let module = VpnHide::default();
        module.target_hookmask.store(u32::MAX, Ordering::Relaxed);
        module.report_status.store(true, Ordering::Relaxed);
        let mut calls = 0;
        module.retire_specialization(|| {
            assert_eq!(module.target_hookmask.load(Ordering::Relaxed), 0);
            assert!(!module.report_status.load(Ordering::Relaxed));
            calls += 1;
        });
        assert_eq!(calls, 1);
    }
}
