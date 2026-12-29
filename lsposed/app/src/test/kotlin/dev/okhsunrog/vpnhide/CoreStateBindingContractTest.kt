package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.diagnostics.toDiagnosticInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.vpnhide_core_ffi.*

class CoreStateBindingContractTest {
    private val implementation =
        CoreNativeImplementation(CoreNativeBackend.BUILTIN, CoreNativeImplementationSource.BUILTIN, null, null, null)
    private val native =
        CoreNativeReadModel(
            boot = null,
            selected = implementation,
            applied = CoreNativeBackend.BUILTIN,
            observed = CoreNativeBackend.BUILTIN,
            displayed = implementation,
            observation = CoreObservationFreshness.CURRENT,
            runtime = CoreNativeRuntimeStatus(CoreNativeBackend.BUILTIN, 1u, 3u, 0u),
            observationError = null,
            kpmObservationError = "KPM inventory unavailable",
            attempts = emptyList(),
            delivery = CoreNativeDeliveryView(CoreNativeBackend.BUILTIN, CoreDeliveryId.Command(8uL), 4uL, "a".repeat(64)),
            policy = CoreApplyState.RestartRequired(CoreRestartScope.TARGET_APPLICATIONS),
            requiredHooks = 3u,
            installedHooks = 3u,
            missingHooks = 0u,
            setup = CoreNativeSetupHealth.SETUP_READY,
            filesystem = CoreNativeFilesystemSetup.DISABLED,
            legacyInstalled = emptyList(),
        )
    private val recovery = CoreRecoveryAccess("held", null, null, null, "running hooks")
    private val run =
        CoreDiagnosticRun(
            routes = null,
            filesystem = null,
            sysInterfaces = null,
            session = 1uL,
            coreEpoch = 7uL,
            bootId = "boot",
            policySha256 = "a".repeat(64),
            runtimeSha256 = "b".repeat(64),
            platformSha256 = null,
            contract = 3u,
            required = emptyList(),
            outcome = CoreDiagnosticOutcome.Running,
            framework = null,
            stale = false,
            binding = null,
            addresses = null,
            procInterfaces = null,
        )
    private val assessment =
        CoreDiagnosticAssessment(
            phase = CoreAssessmentPhase.RUNNING,
            checks = emptyList(),
            verdict = CoreDiagnosticVerdict.UNVERIFIED,
            nativeVerdict = CoreDiagnosticVerdict.UNVERIFIED,
            frameworkVerdict = CoreDiagnosticVerdict.UNVERIFIED,
            nativeControls = emptyList(),
            frameworkControls = emptyList(),
            reuseBlockers = emptyList(),
            failure = null,
            cleanupConfirmed = null,
        )
    private val publication =
        CorePublication(
            coreBuild = "2.0.2",
            backendChoice =
                uniffi.vpnhide_core_ffi.CoreBackendChoiceStatus(
                    migrationOffer = null,
                    revision = 1uL,
                    operation = 8uL,
                    desired = uniffi.vpnhide_core_ffi.CoreBackendPreference.KPM,
                    requestedInBoot = "boot-a",
                    effective = CoreNativeBackend.BUILTIN,
                    capacityBackends = listOf(CoreNativeBackend.BUILTIN, CoreNativeBackend.KPM),
                    stage = uniffi.vpnhide_core_ffi.CoreBackendChoiceStage.BUILTIN_OVERRIDE,
                    options = listOf(uniffi.vpnhide_core_ffi.CoreBackendPreference.AUTO),
                ),
            maintenance =
                uniffi.vpnhide_core_ffi.CoreMaintenanceStatus(
                    operation = 8uL,
                    targetCommit = "a".repeat(40),
                    stage = uniffi.vpnhide_core_ffi.CoreMaintenanceStage.PENDING_RESTART,
                    failure = null,
                ),
            attachmentEvidence = CoreAttachmentEvidence(false, false, true, true),
            zygiskLifecycle = null,
            zygiskRevocation = null,
            autonomousDiagnostics = run,
            autonomousAssessment = assessment,
            recovery = recovery,
            startupError = null,
            storageFault = "storage held",
            epoch = 7uL,
            revision = 12uL,
            configRevision = 4uL,
            config = null,
            operationsInFlight = listOf(8uL),
            mutationHeld = true,
            canSave = false,
            nativeView = native,
            debugLease = true,
            debugLeases = emptyList(),
            operations = emptyList(),
            portsRuntime =
                CorePortsRuntime(
                    CoreApplyState.Applied,
                    CoreApplyState.Failed(CoreApplyError.FIREWALL_REJECTED),
                    CorePortsAttempt(CorePortsSource.EDIT, 7u, null, "family failure", 91uL),
                ),
            heldResources = listOf(CoreConfigPhase.NATIVE),
        )

    @Test
    fun `publication binding preserves native evidence holds and recovery together`() {
        val bound = publication.toState()
        assertEquals("2.0.2", bound.coreBuild)
        assertEquals(listOf(8L), bound.operationsInFlight)
        assertTrue(bound.mutationHeld)
        assertEquals(setOf(ConfigPhase.Native), bound.heldResources)
        assertEquals(CoreApplyState.RestartRequired(CoreRestartScope.TARGET_APPLICATIONS), bound.nativePolicy)
        publication.portsRuntime.ipv6 = CoreApplyState.Unknown
        requireNotNull(publication.portsRuntime.lastAttempt).detail = "later"
        assertEquals("family failure", bound.portsRuntime.lastAttempt?.detail)
        assertEquals(CoreApplyState.Failed(CoreApplyError.FIREWALL_REJECTED), bound.portsRuntime.ipv6)
        assertEquals(publication.backendChoice, bound.backendChoice)
        assertEquals(CoreBackendChoiceStage.BUILTIN_OVERRIDE, bound.backendChoice?.stage)
        assertEquals(CoreNativeBackend.BUILTIN, bound.backendChoice?.effective)
        assertEquals(listOf(CoreBackendPreference.AUTO), bound.backendChoice?.options)
        requireNotNull(publication.backendChoice).desired = uniffi.vpnhide_core_ffi.CoreBackendPreference.AUTO
        assertEquals(uniffi.vpnhide_core_ffi.CoreBackendPreference.KPM, bound.backendChoice?.desired)
        assertEquals(listOf(CoreNativeBackend.BUILTIN, CoreNativeBackend.KPM), bound.backendChoice?.capacityBackends)
        assertEquals(publication.maintenance, bound.maintenance)
        requireNotNull(publication.maintenance).stage = uniffi.vpnhide_core_ffi.CoreMaintenanceStage.VERIFIED
        assertEquals(uniffi.vpnhide_core_ffi.CoreMaintenanceStage.PENDING_RESTART, bound.maintenance?.stage)
        assertEquals(publication.attachmentEvidence, bound.attachmentEvidence)
        publication.attachmentEvidence.kernelLeak = false
        assertTrue(requireNotNull(bound.attachmentEvidence).kernelLeak)
        assertEquals(recovery, bound.recovery)
        assertEquals(run, bound.autonomousDiagnostics)
        assertEquals(assessment, bound.autonomousAssessment)
        assertEquals("storage held", bound.storageFault)
        assertEquals(1, bound.activeCaptures)
        assertEquals(CoreNativeSetupHealth.SETUP_READY, bound.nativeStatus?.setup)
        assertEquals(NativeDeliveryId.Command(8), bound.nativeStatus?.delivery?.id)
        assertEquals(
            "target_applications",
            bound.nativeStatus
                ?.delivery
                ?.result
                ?.restart,
        )
        assertEquals("KPM inventory unavailable", bound.nativeStatus?.kpmObservationError)
        assertEquals(3L, bound.nativeStatus?.requiredHooks)
        native.requiredHooks = 0u
        native.delivery?.wireSha256 = null
        assertEquals(3L, bound.nativeStatus?.requiredHooks)
        assertEquals("a".repeat(64), bound.nativeStatus?.delivery?.wireSha256)
    }

    @Test
    fun `native setup reasons stay typed while the debug export retains stable identifiers`() {
        val model = native.toNativeStatusInfo()
        val codec = kotlinx.serialization.json.Json { classDiscriminator = "kind" }
        val variants =
            CoreNativeSetupHealth.entries.map { model.copy(setup = it) } +
                CoreNativeFilesystemSetup.entries.map { model.copy(filesystem = it) } +
                CoreObservationFreshness.entries.map { model.copy(observation = it) } +
                CoreNativeImplementationSource.entries.map { model.copy(selected = model.selected?.copy(source = it)) } +
                CoreNativeAttemptDisposition.entries.map {
                    model.copy(attempts = listOf(NativeAttemptInfo("boot", 3, 5, model.selected, it)))
                }
        for (sample in variants) {
            val encoded = codec.encodeToString(NativeStatusInfo.serializer(), sample)
            assertEquals(sample, codec.decodeFromString(NativeStatusInfo.serializer(), encoded))
        }
        val result =
            native
                .copy(
                    policy = CoreApplyState.Failed(CoreApplyError.NATIVE_CAPACITY_EXCEEDED),
                    delivery = native.delivery?.copy(id = CoreDeliveryId.Direct(4uL)),
                ).toNativeStatusInfo()
        assertEquals(NativeDeliveryId.Direct(4), result.delivery?.id)
        assertEquals(PolicyDeliveryInfo("failed", reason = "native_capacity_exceeded"), result.delivery?.result)
    }

    @Test
    fun `native delivery context survives export without a boot error`() {
        val codec = kotlinx.serialization.json.Json { classDiscriminator = "kind" }
        val report = CoreNativeCapacityReport(161u, 160u, listOf(CoreNativeCapacityPackage("app", listOf(10123u))))
        val cases =
            listOf(
                CoreNativeDeliveryDetail.Capacity(report) to
                    NativeDeliveryDetail.Capacity(
                        NativeCapacityRefusal(161, 160, listOf(NativeCapacityPackage("app", listOf(10123)))),
                    ),
                CoreNativeDeliveryDetail.Message("short write") to NativeDeliveryDetail.Message("short write"),
            )
        for ((raw, expected) in cases) {
            val reason =
                if (raw is CoreNativeDeliveryDetail.Capacity) {
                    CoreApplyError.NATIVE_CAPACITY_EXCEEDED
                } else {
                    CoreApplyError.NATIVE_REJECTED
                }
            val result =
                native
                    .copy(
                        applied = null,
                        setup = CoreNativeSetupHealth.DELIVERY_FAILED,
                        policy = CoreApplyState.Failed(reason),
                        delivery = native.delivery?.copy(detail = raw),
                    ).toNativeStatusInfo()
            assertEquals(expected, result.delivery?.detail)
            val snapshot = sampleNativeStatus().copy(model = result)
            assertEquals((expected as? NativeDeliveryDetail.Capacity)?.report, snapshot.deliveryCapacity())
            assertEquals(null, snapshot.copy(current = false).deliveryCapacity())
            assertEquals(null, snapshot.copy(model = result.copy(setup = CoreNativeSetupHealth.SETUP_READY)).deliveryCapacity())
            assertEquals(null, result.boot)
            val encoded = codec.encodeToString(NativeStatusInfo.serializer(), result)
            assertEquals(result, codec.decodeFromString(NativeStatusInfo.serializer(), encoded))
        }
        assertEquals(null, native.toNativeStatusInfo().delivery?.detail)
    }

    @Test
    fun `bind actor evidence remains immutable and separate from installed hook masks`() {
        val result =
            CoreScopedBindResult(listOf(CoreBindActor.LIBC), listOf(CoreBindActor.SYSCALL), listOf(CoreControlFailure.PROBE_UNAVAILABLE))
        val info = run.copy(binding = result).toDiagnosticInfo()
        result.proven = emptyList()
        result.leaked = emptyList()
        result.controls = emptyList()
        assertEquals(listOf("libc"), info.binding?.provenActors)
        assertEquals(listOf("syscall"), info.binding?.leakedActors)
        assertEquals(listOf("probe_unavailable"), info.binding?.controls)
    }

    @Test
    fun `address export keeps actor vector and control evidence detached`() {
        val check = CoreAddressCheck(CoreNativeReadActor.SYSCALL, CoreAddressVector.IOCTL_ADDRESS)
        val result = CoreScopedAddressResult(emptyList(), listOf(check), listOf(CoreControlFailure.CLEANUP_UNCONFIRMED))
        val info = run.copy(addresses = result).toDiagnosticInfo()
        check.vector = CoreAddressVector.NETLINK_IPV6
        result.leaked = emptyList()
        assertEquals(listOf("syscall.ioctl_address"), info.addresses?.leakedChecks)
        assertEquals(listOf("cleanup_unconfirmed"), info.addresses?.controls)
    }

    @Test
    fun `proc interface export preserves leaks without inferring pass from a denied read`() {
        val check = CoreProcInterfaceCheck(CoreNativeReadActor.SYSCALL, CoreProcInterfaceSurface.IPV6_ADDRESSES)
        val result = CoreScopedProcInterfaceResult(emptyList(), listOf(check), listOf(CoreControlFailure.PROBE_UNAVAILABLE))
        val info = run.copy(procInterfaces = result).toDiagnosticInfo()
        check.surface = CoreProcInterfaceSurface.DEVICE_STATS
        result.leaked = emptyList()
        result.controls = emptyList()
        assertEquals(listOf("syscall.ipv6_addresses"), info.procInterfaces?.leakedChecks)
        assertEquals(listOf("probe_unavailable"), info.procInterfaces?.controls)
        assertEquals(emptyList<String>(), info.procInterfaces?.provenChecks)
    }

    @Test
    fun `directory export preserves independent actor source and cleanup failure`() {
        val check =
            uniffi.vpnhide_core_ffi.CoreSysInterfaceCheck(
                CoreNativeReadActor.SYSCALL,
                uniffi.vpnhide_core_ffi.CoreSysInterfaceSurface.PROC_IPV6_CONF,
            )
        val result =
            uniffi.vpnhide_core_ffi.CoreScopedSysInterfaceResult(
                emptyList(),
                listOf(check),
                listOf(CoreControlFailure.CLEANUP_UNCONFIRMED),
            )
        val info = run.copy(sysInterfaces = result).toDiagnosticInfo()
        check.surface = uniffi.vpnhide_core_ffi.CoreSysInterfaceSurface.SYS_CLASS_NET
        result.leaked = emptyList()
        assertEquals(listOf("syscall.proc_ipv6_conf"), info.sysInterfaces?.leakedChecks)
        assertEquals(listOf("cleanup_unconfirmed"), info.sysInterfaces?.controls)
    }

    @Test
    fun `lookup export preserves actor operation and incomplete controls without inferring pass`() {
        val check =
            uniffi.vpnhide_core_ffi.CoreFilesystemCheck(
                CoreNativeReadActor.SYSCALL,
                uniffi.vpnhide_core_ffi.CoreSysInterfaceSurface.PROC_IPV6_CONF,
                uniffi.vpnhide_core_ffi.CoreFilesystemVector.STAT,
            )
        val result =
            uniffi.vpnhide_core_ffi.CoreScopedFilesystemResult(
                emptyList(),
                listOf(check),
                listOf(CoreControlFailure.PROBE_UNAVAILABLE),
            )
        val info = run.copy(filesystem = result).toDiagnosticInfo()
        check.vector = uniffi.vpnhide_core_ffi.CoreFilesystemVector.ACCESS
        result.leaked = emptyList()
        assertEquals(listOf("syscall.proc_ipv6_conf.stat"), info.filesystem?.leakedChecks)
        assertEquals(listOf("probe_unavailable"), info.filesystem?.controls)
    }
}
