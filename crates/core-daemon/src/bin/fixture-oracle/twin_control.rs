//! Qualification of the native root/twin replacement with enabled and deliberately disabled filters.
use super::*;
use std::os::unix::fs::PermissionsExt;
use vpnhide_core_daemon::autonomous::kernel_worker;
use vpnhide_core_daemon::autonomous::route_fixture::RouteFixture;
use vpnhide_core_rpc::NativeBackend;
use vpnhide_diagnostic_model::{
    NativeTwinControl, PairedNativeResult, RouteCheck, evaluate_twin_native_fixture,
};
use vpnhide_protocol::hook_ids::{Backend, Hook, KERNEL_HOOK_MASK, KMOD_HOOK_MASK};

pub fn verify(uid: u32, gid: u32, filesystem: bool) -> Result<(), Box<dyn std::error::Error>> {
    let control = Path::new("/proc/vpnhide_ctl");
    let status = vpnhide_core_daemon::activation::read_status(control)?;
    let backend = match status.backend {
        value if value == Backend::Kmod as u32 => NativeBackend::Kmod,
        value if value == Backend::Builtin as u32 => NativeBackend::Builtin,
        _ => return Err("twin qualification requires kmod or Builtin".into()),
    };
    let set_filter = |enabled: bool| {
        let mut mask = KERNEL_HOOK_MASK | KMOD_HOOK_MASK;
        if !filesystem {
            mask &= !Hook::FilesystemIfacePaths.bit();
        }
        let targets = enabled.then_some(vpnhide_protocol::Target {
            uid,
            hookmask: mask,
        });
        let wire = vpnhide_protocol::format_config(false, 0, targets.as_slice());
        vpnhide_core_daemon::activation::deliver_native(control, backend, &wire)
    };
    set_filter(true)?;
    let enabled = measure(uid, gid, filesystem, true, backend);
    set_filter(false)?;
    enabled?;
    measure(uid, gid, filesystem, false, backend)?;
    println!("NATIVE_TWIN_ORACLE=PASS backend={backend:?} filesystem={filesystem} uid={uid}");
    Ok(())
}

pub fn measure(
    uid: u32,
    gid: u32,
    filesystem: bool,
    enabled: bool,
    backend: NativeBackend,
) -> Result<(), Box<dyn std::error::Error>> {
    let rule_dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let mut routes = RouteFixture::create(0x0123_4567_89ab)?;
    routes.enable_rules(rule_dir.path(), uid)?;
    let mut twin = TunFixture::create_twin(0x0123_4567_89ab).map_err(|failure| failure.error)?;
    let mut vpn = TunFixture::create(0x0123_4567_89ab)?;
    let observations =
        kernel_worker::observe_twin(uid, gid, &vpn.spec, &twin.spec, Some(&routes.spec))?;
    let (vpn_end, vpn_cleanup) = vpn.measure_cleanup();
    let (twin_end, twin_cleanup) = twin.measure_cleanup();
    if !cleanup_confirmed(&vpn.spec, &vpn_cleanup) || !cleanup_confirmed(&twin.spec, &twin_cleanup)
    {
        return Err("native twin teardown could not be confirmed".into());
    }
    let candidate = evaluate_twin_native_fixture(
        &vpn.spec,
        [
            &vpn.negative,
            &vpn.root_start,
            &observations.vpn,
            &vpn_end,
            &vpn_cleanup,
        ],
        NativeTwinControl {
            collector: vpnhide_diagnostic_model::NativeCollector::CoreWorker,
            spec: &twin.spec,
            root_start: &twin.root_start,
            protected: &observations.twin,
            root_end: &twin_end,
            cleanup: &twin_cleanup,
        },
    );
    println!(
        "NATIVE_TWIN_RESULT enabled={enabled} {}",
        serde_json::to_string(&candidate)?
    );
    verify_routes(routes, &observations.vpn, enabled)?;
    // On 4.x the kernel must deny both interfaces in both boots. On 5.4
    // the first bind can be permitted or gated, depending on backports.
    // The KPM harness separately checks errno and socket readback across
    // boots, so a one-sided denial cannot pass as a native gate.
    let kernel = vpnhide_activator::sys::uname()?;
    let series = vpnhide_core_daemon::payloads::kmi::series(&kernel.release)
        .ok_or("unknown test kernel series")?;
    let gated = backend.kernel_gated_hooks(series.major << 16 | series.minor << 8);
    let measured_54_gate = backend == NativeBackend::Kpm
        && (series.major, series.minor) == (5, 4)
        && candidate.bind_request_denied;
    let binding_ok = if gated & Hook::SocketBindInterface.bit() != 0 || measured_54_gate {
        candidate.bind_request_denied
            && candidate.binding.controls.is_empty()
            && candidate.binding.leaked.is_empty()
    } else if enabled {
        candidate.binding.complete()
    } else {
        candidate.binding.leaked.len() == BindActor::ALL.len()
    };
    if !binding_ok {
        return Err("unexpected TUN binding result".into());
    }
    if enabled {
        if !complete(&candidate, filesystem) {
            return Err("native twin failed to confirm filtering".into());
        }
    } else if !leaks(&candidate, filesystem) {
        return Err("native twin failed to expose disabled filtering".into());
    }
    Ok(())
}

fn verify_routes(
    routes: RouteFixture,
    worker: &NativeMeasurement,
    enabled: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let worker = worker
        .routes
        .as_ref()
        .ok_or("route worker sample missing")?;
    let count = RouteCheck::required().len() + RouteCheck::rules().count();
    let outcome = routes.finish(
        worker,
        vpnhide_diagnostic_model::NativeCollector::CoreWorker,
    );
    println!(
        "NATIVE_TWIN_ROUTES={}",
        serde_json::to_string(&outcome.result)?
    );
    if !outcome.interfaces_clean || !outcome.rules_clean {
        return Err("route/rule cleanup could not be confirmed".into());
    }
    if enabled {
        if !outcome.result.complete() || outcome.result.proven.len() != count {
            return Err("route and rule twin did not confirm filtering".into());
        }
    } else if !outcome.result.failures.is_empty() || outcome.result.leaked.len() != count {
        return Err("route and rule root/twin failed to expose disabled filtering".into());
    }
    Ok(())
}

fn complete(result: &PairedNativeResult, filesystem: bool) -> bool {
    matches!(&result.native, ScopedNativeResult::Proven { checks } if checks.len() == 4)
        && result.addresses.complete()
        && result.proc_interfaces.complete()
        && (!filesystem || (result.sys_interfaces.complete() && result.filesystem.complete()))
}

fn leaks(result: &PairedNativeResult, filesystem: bool) -> bool {
    matches!(&result.native, ScopedNativeResult::Leaked { checks, incomplete }
        if checks.len() == 4 && incomplete.is_empty())
        && result.addresses.leaked.len() == AddressCheck::required().len()
        && result.proc_interfaces.leaked.len() == ProcInterfaceCheck::required().len()
        && (!filesystem
            || (result.sys_interfaces.leaked.len() == SysInterfaceCheck::required().len()
                && result.filesystem.leaked.len() == FilesystemCheck::required().len()))
}
