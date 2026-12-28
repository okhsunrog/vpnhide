//! Check preservation of the exact neutral TUN on each measured surface.
use super::native_pair::{PairedNativeResult, evaluate_with_controls};
use super::*;

pub struct NativeTwinControl<'a> {
    pub collector: NativeCollector,
    pub spec: &'a NativeFixtureSpec,
    pub root_start: &'a NativeMeasurement,
    pub protected: &'a NativeMeasurement,
    pub root_end: &'a NativeMeasurement,
    pub cleanup: &'a NativeMeasurement,
}

/// Use the root controls to qualify exposure of the VPN fixture. Require
/// positive visibility of its ordinary twin before reporting successful hiding.
/// A missing twin cannot erase an already qualified exposure.
pub fn evaluate_twin_native_fixture(
    spec: &NativeFixtureSpec,
    samples: [&NativeMeasurement; 5],
    twin: NativeTwinControl<'_>,
) -> PairedNativeResult {
    let twin_spec = twin.spec;
    let observations = [twin.root_start, twin.protected, twin.root_end];
    let qualified = twin_spec.valid_twin()
        && twin_spec.session == NativeFixtureSpec::twin_session(spec.session)
        && twin_spec.interface.index != spec.interface.index
        && twin_spec.mtu == spec.mtu
        && twin_spec.flags == spec.flags
        && observations.iter().all(|value| value.bounded())
        && cleanup_confirmed(twin_spec, twin.cleanup);
    // A blanket Android restriction also rejects binding to the ordinary TUN
    // and loopback. Require both readers, intact readbacks, and real root
    // bindings to the twin before and after the child observation.
    let bind_denial = qualified
        && [samples[2], twin.protected]
            .iter()
            .all(|sample| sample.binding.as_ref().is_some_and(BindMeasurement::denied))
        && [twin.root_start, twin.root_end].iter().all(|sample| {
            sample.binding.as_ref().is_some_and(|measurement| {
                BindActor::ALL.into_iter().all(|actor| {
                    measurement
                        .actor(actor)
                        .0
                        .bound_to(&twin_spec.interface.name)
                })
            })
        });
    // GETLINK and /proc/net interface reads cover the whole namespace.
    // The second read in the actual app is an independent denial control.
    // A Core child can have different SELinux access and cannot substitute.
    let app_control =
        (qualified && twin.collector == NativeCollector::AndroidWorker).then_some(twin.protected);
    let mut result = evaluate_with_controls(spec, samples, app_control, bind_denial);
    if app_control.is_some() {
        result.android_paths = AndroidPathDenials::observe(spec, samples, &twin);
    }
    let kept = |predicate: &dyn Fn(&NativeMeasurement) -> bool| {
        qualified && observations.iter().all(|sample| predicate(sample))
    };
    let missing = ControlFailure::OrdinaryObjectsChanged;

    if let ScopedNativeResult::Proven { checks } = &mut result.native {
        checks.retain(|&check| kept(&|sample| native_control_visible(twin_spec, sample, check)));
        if checks.is_empty() {
            result.native = ScopedNativeResult::Unverified {
                reason: missing,
                observed_leaks: Vec::new(),
            };
        }
    }
    result.addresses.proven.retain(|&check| {
        if kept(&|sample| {
            sample
                .addresses
                .as_ref()
                .is_some_and(|value| address::control_visible(twin_spec, check, value))
        }) {
            true
        } else {
            result.addresses.failures.push(NativeControlIssue {
                check: Some(check),
                reason: missing,
            });
            false
        }
    });
    let name = &twin_spec.interface.name;
    retain_control(
        &mut result.binding.proven,
        &mut result.binding.controls,
        |actor| {
            kept(&|sample| {
                sample
                    .binding
                    .as_ref()
                    .is_some_and(|value| value.actor(actor).0.bound_to(name))
            })
        },
    );
    retain_control(
        &mut result.proc_interfaces.proven,
        &mut result.proc_interfaces.controls,
        |check| kept(&|sample| proc_visible(twin_spec, sample, check)),
    );
    retain_control(
        &mut result.sys_interfaces.proven,
        &mut result.sys_interfaces.controls,
        |check| {
            kept(&|sample| {
                sample.sys_interfaces.as_ref().is_some_and(|value| {
                    value.entries.iter().any(|entry| {
                        entry.check == check
                            && entry
                                .names
                                .value()
                                .is_some_and(|names| names.contains(name))
                    })
                })
            })
        },
    );
    retain_control(
        &mut result.filesystem.proven,
        &mut result.filesystem.controls,
        |check| {
            kept(&|sample| {
                sample.filesystem.as_ref().is_some_and(|value| {
                    value
                        .entries
                        .iter()
                        .any(|entry| entry.check == check && entry.fixture == Sample::Value(true))
                })
            })
        },
    );
    result
}

fn retain_control<T: Copy>(
    proven: &mut Vec<T>,
    controls: &mut Vec<ControlFailure>,
    visible: impl Fn(T) -> bool,
) {
    let before = proven.len();
    proven.retain(|&value| visible(value));
    let failure = ControlFailure::OrdinaryObjectsChanged;
    if proven.len() < before && !controls.contains(&failure) {
        controls.push(failure);
    }
}

fn proc_visible(
    spec: &NativeFixtureSpec,
    sample: &NativeMeasurement,
    check: ProcInterfaceCheck,
) -> bool {
    let Some(actor) = sample
        .proc_interfaces
        .as_ref()
        .and_then(|value| value.actors.iter().find(|actor| actor.actor == check.actor))
    else {
        return false;
    };
    match check.surface {
        ProcInterfaceSurface::DeviceStats => actor
            .devices
            .value()
            .is_some_and(|names| names.contains(&spec.interface.name)),
        ProcInterfaceSurface::Ipv6Addresses => actor.ipv6.value().is_some_and(|rows| {
            let address = fixture_addresses(spec.session).1;
            rows.iter().any(|row| {
                row.address == address
                    && row.index == Some(spec.interface.index)
                    && row.name.as_ref() == Some(&spec.interface.name)
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_twin_netlink_read_withholds_only_its_proof_and_preserves_leaks() {
        let (vpn, negative, root) = crate::native_pair::tests::fixture();
        let mut twin = vpn.clone();
        twin.session = NativeFixtureSpec::twin_session(vpn.session);
        twin.interface = InterfaceId {
            name: format!("vht{:012x}", twin.session & 0xffff_ffff_ffff),
            index: vpn.interface.index + 1,
        };
        let mut twin_root = root.clone();
        for list in [&mut twin_root.ifaddrs, &mut twin_root.links] {
            let Sample::Value(rows) = list else {
                panic!("missing fixture list")
            };
            rows[1].name = twin.interface.name.clone();
            rows[1].index = Some(twin.interface.index);
        }
        let mut twin_worker = twin_root.clone();
        twin_worker.links = negative.links.clone();
        let evaluate = |collector, worker, twin_worker| {
            evaluate_twin_native_fixture(
                &vpn,
                [&negative, &root, worker, &root, &negative],
                NativeTwinControl {
                    collector,
                    spec: &twin,
                    root_start: &twin_root,
                    protected: twin_worker,
                    root_end: &twin_root,
                    cleanup: &negative,
                },
            )
        };
        let compare =
            |worker, twin_worker| evaluate(NativeCollector::CoreWorker, worker, twin_worker).native;
        assert!(
            matches!(compare(&negative, &twin_root), ScopedNativeResult::Proven { checks } if checks.len() == 4)
        );
        assert!(
            matches!(compare(&negative, &twin_worker), ScopedNativeResult::Proven { checks } if checks.len() == 3 && !checks.contains(&NativeCheck::NetlinkGetlink))
        );
        assert!(
            matches!(compare(&root, &negative), ScopedNativeResult::Leaked { checks, .. } if checks.len() == 4)
        );
        let mut denied = negative.clone();
        denied.links = Sample::Error(ProbeError::GetlinkSendDenied(13));
        for (collector, expected) in [
            (NativeCollector::AndroidWorker, true),
            (NativeCollector::CoreWorker, false),
        ] {
            assert_eq!(
                evaluate(collector, &denied, &denied)
                    .link_request_denial
                    .is_some(),
                expected
            );
        }
        let mut ambiguous = denied.clone();
        ambiguous.links = Sample::Error(ProbeError::Errno(13));
        assert!(
            evaluate(NativeCollector::AndroidWorker, &denied, &ambiguous)
                .link_request_denial
                .is_none()
        );
    }
}
