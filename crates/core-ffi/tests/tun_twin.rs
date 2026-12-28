#![cfg(target_os = "linux")]

use std::io;
use vpnhide_core_daemon::autonomous::native_fixture::TunFixture;
use vpnhide_core_ffi::{CoreDiagnosticWorkerTask, observe_diagnostic_fixture};
use vpnhide_diagnostic_model::{
    DiagnosticWorkerTask, NativeCollector, NativeTwinControl, ScopedNativeResult,
    WorkerNativeReport, cleanup_confirmed, evaluate_twin_native_fixture,
};

#[test]
#[ignore = "requires an isolated network namespace with lo up and /dev/net/tun"]
fn android_collector_reports_both_real_interfaces_and_a_visible_signal() -> io::Result<()> {
    assert_ne!(
        std::fs::read_link("/proc/self/ns/net")?,
        std::path::PathBuf::from(std::env::var_os("VPNHIDE_HOST_NETNS").unwrap())
    );
    let session = 0x0123_4567_89a1;
    let mut twin = TunFixture::create_twin(session).map_err(|e| e.error)?;
    let mut vpn = TunFixture::create(session)?;
    let task = DiagnosticWorkerTask {
        session,
        core_epoch: 1,
        native_collector: NativeCollector::AndroidWorker,
        read_twin: true,
        framework: false,
        fixture: Some(vpn.spec.clone()),
        routes: None,
    };
    let app = observe_diagnostic_fixture(CoreDiagnosticWorkerTask::from(task)).unwrap();
    let wire = serde_json::to_vec(&WorkerNativeReport::from(app)).unwrap();
    assert!(wire.len() < vpnhide_core_rpc::MAX_FRAME_BYTES);
    let observed: WorkerNativeReport = serde_json::from_slice(&wire).unwrap();
    let (vpn_end, vpn_gone) = vpn.measure_cleanup();
    let (twin_end, twin_gone) = twin.measure_cleanup();
    assert!(cleanup_confirmed(&vpn.spec, &vpn_gone));
    assert!(cleanup_confirmed(&twin.spec, &twin_gone));
    let probe = observed.measurement().unwrap();
    let control = observed.twin().unwrap();
    // Both TUNs have the same MTU. A read of the first one twice must fail.
    for (reading, expected) in [(probe, &vpn.spec), (control, &twin.spec)] {
        assert!(reading.bounded_for_routes(None));
        assert_eq!(
            reading
                .binding
                .as_ref()
                .unwrap()
                .libc_fixture
                .final_device
                .value(),
            Some(&expected.interface.name)
        );
    }
    let result = evaluate_twin_native_fixture(
        &vpn.spec,
        [&vpn.negative, &vpn.root_start, probe, &vpn_end, &vpn_gone],
        NativeTwinControl {
            collector: NativeCollector::AndroidWorker,
            spec: &twin.spec,
            root_start: &twin.root_start,
            protected: control,
            root_end: &twin_end,
            cleanup: &twin_gone,
        },
    );
    assert!(matches!(result.native, ScopedNativeResult::Leaked { .. }));
    assert!(!result.addresses.leaked.is_empty());
    Ok(())
}
