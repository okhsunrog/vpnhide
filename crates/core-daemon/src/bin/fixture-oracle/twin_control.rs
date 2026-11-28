//! Qualification of the native root/twin replacement against the Core RAW collector.
use super::*;
use std::os::unix::fs::PermissionsExt;
use vpnhide_core_daemon::autonomous::kernel_worker::qualification;
use vpnhide_core_daemon::autonomous::route_fixture::RouteFixture;
use vpnhide_core_rpc::NativeBackend;
use vpnhide_diagnostic_model::{
    NativeTwinControl, PairedNativeResult, RouteCheck, evaluate_paired_native_fixture,
    evaluate_paired_route_fixture, evaluate_twin_native_fixture,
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
    let measure = |enabled| {
        let rule_dir = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let mut routes = RouteFixture::create(0x0123_4567_89ab)?;
        routes.enable_rules(rule_dir.path(), uid)?;
        let mut twin =
            TunFixture::create_twin(0x0123_4567_89ab).map_err(|failure| failure.error)?;
        let mut vpn = TunFixture::create(0x0123_4567_89ab)?;
        let observations =
            qualification::observe_twin(uid, gid, &vpn.spec, &twin.spec, &routes.spec)?;
        let reference = if enabled {
            Some(qualification::observe_reference(
                status.backend,
                uid,
                gid,
                &vpn.spec.interface.name,
                &routes.spec,
            )?)
        } else {
            None
        };
        let (vpn_end, vpn_cleanup) = vpn.measure_cleanup();
        let (twin_end, twin_cleanup) = twin.measure_cleanup();
        if !cleanup_confirmed(&vpn.spec, &vpn_cleanup)
            || !cleanup_confirmed(&twin.spec, &twin_cleanup)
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
        verify_routes(routes, &observations.vpn, reference.as_ref())?;
        if let Some((raw, protected)) = reference {
            let actual = evaluate_paired_native_fixture(
                &vpn.spec,
                [
                    &vpn.negative,
                    &vpn.root_start,
                    &protected,
                    &vpn_end,
                    &vpn_cleanup,
                ],
                Some(&raw),
            );
            println!(
                "NATIVE_TWIN_RAW_REFERENCE={}",
                serde_json::to_string(&actual)?
            );
            if !complete(&actual, filesystem)
                || !complete(&candidate, filesystem)
                || candidate.native != actual.native
                || candidate.addresses != actual.addresses
                || candidate.binding != actual.binding
                || candidate.proc_interfaces != actual.proc_interfaces
                || (filesystem
                    && (candidate.filesystem != actual.filesystem
                        || candidate.sys_interfaces != actual.sys_interfaces))
            {
                println!(
                    "NATIVE_TWIN_SAMPLES={}",
                    serde_json::json!({
                        "vpn": vpn.spec, "twin": twin.spec, "root_vpn": vpn.root_start, "root_twin": twin.root_start,
                        "protected_vpn": observations.vpn, "protected_twin": observations.twin,
                        "raw": raw, "reference_protected": protected,
                    })
                );
                return Err("native twin and RAW must both confirm the expected reads".into());
            }
        } else if !leaks(&candidate, filesystem) {
            return Err("native twin failed to expose disabled filtering".into());
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    set_filter(true)?;
    let enabled = measure(true);
    set_filter(false)?;
    enabled?;
    measure(false)?;
    println!("NATIVE_TWIN_ORACLE=PASS backend={backend:?} filesystem={filesystem} uid={uid}");
    Ok(())
}

fn verify_routes(
    routes: RouteFixture,
    worker: &NativeMeasurement,
    raw_reference: Option<&(NativeMeasurement, NativeMeasurement)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let worker = worker
        .routes
        .as_ref()
        .ok_or("route worker sample missing")?;
    let spec = routes.spec.clone();
    let negative = routes.negative.clone();
    let start = routes.start.clone();
    let count = RouteCheck::required().len() + RouteCheck::rules().count();
    let outcome = routes.finish(worker, None, false);
    println!(
        "NATIVE_TWIN_ROUTES={}",
        serde_json::to_string(&outcome.result)?
    );
    if !outcome.interfaces_clean || !outcome.rules_clean {
        return Err("route/rule cleanup could not be confirmed".into());
    }
    if let Some((raw, protected)) = raw_reference {
        let reference = evaluate_paired_route_fixture(
            &spec,
            [
                Some(&negative),
                Some(&start),
                protected.routes.as_ref(),
                Some(&outcome.end),
                Some(&outcome.cleanup),
            ],
            raw.routes.as_ref(),
            outcome.interfaces_clean,
        );
        println!(
            "NATIVE_TWIN_RAW_ROUTES={}",
            serde_json::to_string(&reference)?
        );
        if reference != outcome.result
            || !outcome.result.complete()
            || outcome.result.proven.len() != count
        {
            return Err("route and rule root/twin must match RAW".into());
        }
    } else if !outcome.result.failures.is_empty() || outcome.result.leaked.len() != count {
        return Err("route and rule root/twin failed to expose disabled filtering".into());
    }
    Ok(())
}

fn complete(result: &PairedNativeResult, filesystem: bool) -> bool {
    matches!(&result.native, ScopedNativeResult::Proven { checks } if checks.len() == 4)
        && result.addresses.complete()
        && result.binding.complete()
        && result.proc_interfaces.complete()
        && (!filesystem || (result.sys_interfaces.complete() && result.filesystem.complete()))
}

fn leaks(result: &PairedNativeResult, filesystem: bool) -> bool {
    matches!(&result.native, ScopedNativeResult::Leaked { checks, incomplete }
        if checks.len() == 4 && incomplete.is_empty())
        && result.addresses.leaked.len() == AddressCheck::required().len()
        && result.binding.leaked.len() == BindActor::ALL.len()
        && result.proc_interfaces.leaked.len() == ProcInterfaceCheck::required().len()
        && (!filesystem
            || (result.sys_interfaces.leaked.len() == SysInterfaceCheck::required().len()
                && result.filesystem.leaked.len() == FilesystemCheck::required().len()))
}
