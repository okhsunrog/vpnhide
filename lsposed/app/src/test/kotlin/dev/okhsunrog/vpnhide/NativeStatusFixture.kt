package dev.okhsunrog.vpnhide

import uniffi.vpnhide_core_ffi.CoreNativeFilesystemSetup
import uniffi.vpnhide_core_ffi.CoreNativeImplementationSource
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth
import uniffi.vpnhide_core_ffi.CoreObservationFreshness

internal fun sampleNativeStatus(
    selected: NativeBackendId = NativeBackendId.Builtin,
    observed: NativeBackendId = selected,
    current: Boolean = true,
    boot: NativeBootStatus? = null,
    installedHooks: Long = KERNEL_HOOKS.toHookMask(),
): NativeStatusSnapshot {
    val implementation = NativeImplementationInfo(selected, CoreNativeImplementationSource.BUILTIN, null, null, null)
    return NativeStatusSnapshot(
        current,
        7,
        3,
        1,
        0,
        NativeStatusInfo(
            boot = boot,
            selected = implementation,
            applied = selected,
            observed = observed,
            displayed = implementation,
            observation = CoreObservationFreshness.CURRENT,
            runtime = NativeRuntimeInfo(observed, 0, installedHooks, 0),
            observationError = null,
            attempts = emptyList(),
            delivery = NativeDeliveryInfo(selected, NativeDeliveryId.Direct(1), 0, PolicyDeliveryInfo("applied"), "a".repeat(64)),
            requiredHooks = installedHooks,
            installedHooks = installedHooks,
            missingHooks = 0,
            setup = CoreNativeSetupHealth.SETUP_READY,
            filesystem = CoreNativeFilesystemSetup.DISABLED,
            processCoverageComplete = false,
            legacyInstalled = emptyList(),
        ),
    )
}
