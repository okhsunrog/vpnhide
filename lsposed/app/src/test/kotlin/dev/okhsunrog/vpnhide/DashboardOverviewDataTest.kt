package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.diagnostics.AutonomousAvailability
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreNativeFilesystemSetup as Paths
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth as Setup
import uniffi.vpnhide_core_ffi.CoreZygiskHookStatus as Hooks

class DashboardOverviewDataTest {
    @Test fun `layer verdicts stay independent of an optional hook report`() {
        val done = CoreAssessmentPhase.FINISHED
        val ok = CoreDiagnosticVerdict.PROVEN
        for (hooks in listOf(null, Hooks.MISSING, Hooks.INSTALLED, Hooks.PARTIAL)) {
            assertEquals(LayerTone.Success, measuredLayer(ok, done, hooks = hooks).tone)
            assertEquals(LayerTone.Error, measuredLayer(CoreDiagnosticVerdict.LEAKED, done, hooks = hooks).tone)
            assertEquals(LayerTone.Neutral, measuredLayer(CoreDiagnosticVerdict.UNVERIFIED, done, hooks = hooks).tone)
        }
        assertEquals(LayerTone.Error, measuredLayer(ok, done, hooks = Hooks.FAILED).tone)
        assertEquals(R.string.dashboard_layer_ok_auto, measuredLayer(ok, done, auto = true).label)
        assertEquals(LayerTone.Neutral, measuredLayer(null, null).tone)
        assertEquals(LayerTone.Neutral, measuredLayer(ok, CoreAssessmentPhase.RUNNING).tone)
        assertEquals(
            R.string.dashboard_leak,
            measuredLayer(CoreDiagnosticVerdict.LEAKED, CoreAssessmentPhase.INFRASTRUCTURE).label,
        )
        assertEquals(
            4,
            Hooks.entries
                .map(::workerHookLabel)
                .distinct()
                .size,
        )
    }

    private val complete =
        CoreDiagnosticAssessment(
            CoreAssessmentPhase.FINISHED,
            emptyList(),
            CoreDiagnosticVerdict.PROVEN,
            emptyList(),
            emptyList(),
            emptyList(),
            null,
            null,
            CoreDiagnosticVerdict.PROVEN,
            CoreDiagnosticVerdict.PROVEN,
        )
    private val ready = CoreDashboardData(CoreHealth.Ready, ports = CorePortsHealth.Disabled, portsTargets = 0)

    private fun status(
        run: CoreDiagnosticAssessment? = complete,
        core: CoreDashboardData = ready,
        java: LsposedState? = LsposedState.Active(null, 1),
        native: Setup? = Setup.SETUP_READY,
        empty: Boolean = false,
        issue: Boolean = false,
        availability: AutonomousAvailability = AutonomousAvailability.Published,
        paths: Paths = Paths.DISABLED,
    ) = core.dashboardHeadline(run, java, native, empty, issue, availability, paths.showPathReboot(run))

    private fun leaking(vararg checks: CoreRequiredCheck) =
        complete.copy(
            verdict = CoreDiagnosticVerdict.LEAKED,
            checks = checks.map { CoreCheckAssessment(it, CoreCheckOutcome.Leaked, false, emptyList()) },
        )

    @Test fun `path changes need a reboot until the kernel applies the setting`() {
        val run = leaking(CoreRequiredCheck.SYS_INTERFACES, CoreRequiredCheck.FILESYSTEM)
        assertEquals(DashboardHeadline.Reboot, status(run, native = Setup.PARTIAL_HOOKS, paths = Paths.PENDING_ENABLE))
        assertEquals(DashboardHeadline.Reboot, status(leaking(CoreRequiredCheck.FILESYSTEM), paths = Paths.PENDING_ENABLE))
        assertEquals(DashboardHeadline.Reboot, status(paths = Paths.PENDING_DISABLE))
        assertEquals(DashboardHeadline.Reboot, status(run = null, paths = Paths.PENDING_ENABLE))
        assertEquals(DashboardHeadline.Leaked, status(run, paths = Paths.ENABLED))
        assertEquals(DashboardHeadline.Leaked, status(run, paths = Paths.SETUP_ERROR))
        assertEquals(DashboardHeadline.Leaked, status(run, paths = Paths.PENDING_DISABLE))
    }

    @Test fun `pending path activation cannot explain unrelated or unattributed leaks`() {
        for (check in listOf(CoreRequiredCheck.IOCTL_FLAGS, CoreRequiredCheck.FRAMEWORK_CALLBACKS, CoreRequiredCheck.PORTS)) {
            val mixed = leaking(CoreRequiredCheck.SYS_INTERFACES, CoreRequiredCheck.FILESYSTEM, check)
            assertEquals(DashboardHeadline.Leaked, status(mixed, paths = Paths.PENDING_ENABLE))
            assertEquals(DashboardHeadline.Leaked, status(leaking(check), paths = Paths.PENDING_ENABLE))
        }
        assertEquals(DashboardHeadline.Leaked, status(leaking(), paths = Paths.PENDING_ENABLE))
    }

    @Test fun `waiting for the first publication after a reboot is not a failed check`() {
        val first = AutonomousAvailability.NoRun
        assertEquals(DashboardHeadline.AwaitingFirstCheck, status(run = null, availability = first))
        assertEquals(DashboardHeadline.NeedsSetup, status(run = null, availability = first, issue = true))
        assertEquals(DashboardHeadline.Reboot, status(run = null, availability = first, java = LsposedState.NeedsReboot(null)))
        assertEquals(DashboardHeadline.Unavailable, status(run = null, availability = AutonomousAvailability.IncompletePublication))
    }

    @Test fun `a pending package list explains the delay but never masks an actual leak or a setup issue`() {
        val waiting = Setup.WAITING_FOR_PACKAGES
        assertEquals(DashboardHeadline.WaitingForApps, status(run = null, native = waiting, java = null))
        assertEquals(DashboardHeadline.WaitingForApps, status(native = waiting))
        assertEquals(DashboardHeadline.Leaked, status(leaking(CoreRequiredCheck.IOCTL_FLAGS), native = waiting))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = waiting, issue = true))
        assertEquals(DashboardHeadline.Reboot, status(native = waiting, java = LsposedState.NeedsReboot(null)))
        assertEquals(R.string.native_status_waiting_for_packages, nativeSetupResource(waiting))
    }

    @Test fun `only joined active layers with a current complete run can present success`() {
        assertEquals(DashboardHeadline.Hidden, status())
        assertEquals(DashboardHeadline.Ready, status(java = LsposedState.Active(null, 0), empty = true))
        assertEquals(DashboardHeadline.Hidden, status(native = Setup.PARTIAL_HOOKS))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = Setup.PARTIAL_HOOKS, issue = true))
        assertEquals(DashboardHeadline.NeedsSetup, status(java = LsposedState.NotInstalled))
        assertEquals(DashboardHeadline.Reboot, status(java = LsposedState.NeedsReboot(null)))
        assertEquals(DashboardHeadline.Refreshing, status(java = null))
        assertEquals(DashboardHeadline.NeedsSetup, status(core = ready.copy(health = CoreHealth.Stale)))
        assertEquals(DashboardHeadline.NeedsSetup, status(core = ready.copy(health = CoreHealth.ProtocolMismatch)))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = Setup.DELIVERY_FAILED))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = Setup.DELIVERY_PENDING))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = Setup.DELIVERY_UNKNOWN))
        assertEquals(DashboardHeadline.NeedsSetup, status(native = null))
    }

    @Test fun `a confirmed Zygisk publication explains when settings take effect without hiding leaks`() {
        assertEquals(R.string.native_status_zygisk_ready, nativeSetupResource(Setup.SETUP_READY, NativeBackendId.Zygisk))
        assertEquals(R.string.native_status_ready, nativeSetupResource(Setup.SETUP_READY, NativeBackendId.Kpm))
        assertEquals(R.string.native_status_pending, nativeSetupResource(Setup.DELIVERY_PENDING, NativeBackendId.Zygisk))
        val leak = complete.copy(verdict = CoreDiagnosticVerdict.LEAKED)
        assertEquals(DashboardHeadline.Leaked, status(leak, native = Setup.SETUP_READY))
    }

    @Test fun `unconfirmed is distinct from leak and historical results never count`() {
        assertEquals(DashboardHeadline.Unavailable, status(run = null))
        assertEquals(DashboardHeadline.Unavailable, status(complete.copy(cleanupConfirmed = false)))
        assertEquals(DashboardHeadline.Running, status(complete.copy(phase = CoreAssessmentPhase.RUNNING)))
        assertEquals(DashboardHeadline.Incomplete, status(complete.copy(verdict = CoreDiagnosticVerdict.UNVERIFIED)))
        val interrupted = complete.copy(phase = CoreAssessmentPhase.INFRASTRUCTURE)
        assertEquals(DashboardHeadline.Unavailable, status(interrupted))
        assertEquals(
            DashboardHeadline.Leaked,
            status(interrupted.copy(verdict = CoreDiagnosticVerdict.LEAKED), empty = true, issue = true),
        )
    }

    @Test fun `failed removal and pending delivery remain visible after passing checks`() {
        assertEquals(DashboardHeadline.Ports, status(core = ready.copy(ports = CorePortsHealth.Failed)))
        assertEquals(DashboardHeadline.Ports, status(core = ready.copy(portsTargets = 1, ports = CorePortsHealth.Pending)))
        assertEquals(DashboardHeadline.Hidden, status(core = ready.copy(portsTargets = 1, ports = CorePortsHealth.Applied)))
    }
}
