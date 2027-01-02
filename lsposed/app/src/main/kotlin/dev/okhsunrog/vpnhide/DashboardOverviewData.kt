package dev.okhsunrog.vpnhide

import androidx.annotation.StringRes
import dev.okhsunrog.vpnhide.diagnostics.AutonomousAvailability
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict
import uniffi.vpnhide_core_ffi.CoreNativeFilesystemSetup
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreZygiskHookStatus
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth as Setup

internal enum class DashboardHeadline(
    @StringRes val title: Int,
    @StringRes val subtitle: Int,
) {
    Hidden(R.string.dashboard_hero_protected_title, R.string.dashboard_hero_protected_subtitle),
    Ready(R.string.dashboard_ready, R.string.dashboard_choose_apps),
    Leaked(R.string.dashboard_leak, R.string.dashboard_see_checks),
    Incomplete(R.string.dashboard_incomplete, R.string.dashboard_see_checks),
    Running(R.string.dashboard_hero_checking_title, R.string.autonomous_running),
    WaitingForApps(R.string.native_status_waiting_for_packages, R.string.native_status_waiting_for_packages_detail),
    AwaitingFirstCheck(R.string.dashboard_protection_not_verified, R.string.dashboard_awaiting_first_check),
    Unavailable(R.string.dashboard_hero_could_not_check_title, R.string.dashboard_see_checks),
    Refreshing(R.string.dashboard_hero_checking_title, R.string.dashboard_updating),
    NeedsSetup(R.string.dashboard_hero_attention_title, R.string.dashboard_see_setup),
    Reboot(R.string.dashboard_hero_attention_title, R.string.dashboard_reboot_needed),
    Ports(R.string.dashboard_hero_attention_title, R.string.dashboard_ports_problem),
}

/** The current kernel can still expose paths until the requested hooks load.
 * Preserve the measurements in details. Any unrelated leak keeps priority. */
internal fun CoreNativeFilesystemSetup.showPathReboot(measurement: CoreDiagnosticAssessment?): Boolean {
    val enabling = this == CoreNativeFilesystemSetup.PENDING_ENABLE
    if (!enabling && this != CoreNativeFilesystemSetup.PENDING_DISABLE) return false
    if (measurement?.verdict != CoreDiagnosticVerdict.LEAKED) return true
    if (!enabling) return false
    val leaks = measurement.checks.filter { it.outcome == CoreCheckOutcome.Leaked }
    return leaks.isNotEmpty() &&
        leaks.all { it.check == CoreRequiredCheck.SYS_INTERFACES || it.check == CoreRequiredCheck.FILESYSTEM }
}

/** Do not promote a successful scoped test to overall readiness on its own.
 * The caller passes only current evidence and joined Java metadata. */
internal fun CoreDashboardData.dashboardHeadline(
    measurement: CoreDiagnosticAssessment?,
    java: LsposedState?,
    native: Setup?,
    noTargets: Boolean,
    setupIssue: Boolean,
    availability: AutonomousAvailability,
    pathReboot: Boolean,
): DashboardHeadline =
    when {
        measurement?.verdict == CoreDiagnosticVerdict.LEAKED && !pathReboot -> DashboardHeadline.Leaked
        health == CoreHealth.Connecting -> DashboardHeadline.Refreshing
        health != CoreHealth.Ready -> DashboardHeadline.NeedsSetup
        java is LsposedState.NeedsReboot -> DashboardHeadline.Reboot
        java != null && java !is LsposedState.Active -> DashboardHeadline.NeedsSetup
        native == Setup.WAITING_FOR_PACKAGES && !setupIssue -> DashboardHeadline.WaitingForApps
        java == null -> DashboardHeadline.Refreshing
        !native.readyForDashboard() -> DashboardHeadline.NeedsSetup
        portsNeedAttention -> DashboardHeadline.Ports
        setupIssue -> DashboardHeadline.NeedsSetup
        pathReboot -> DashboardHeadline.Reboot
        else -> measurement.resultHeadline(availability, noTargets)
    }

private fun CoreDiagnosticAssessment?.resultHeadline(
    availability: AutonomousAvailability,
    noTargets: Boolean,
): DashboardHeadline =
    when {
        availability == AutonomousAvailability.NoRun -> DashboardHeadline.AwaitingFirstCheck
        this?.phase == CoreAssessmentPhase.RUNNING -> DashboardHeadline.Running
        this?.phase != CoreAssessmentPhase.FINISHED || cleanupConfirmed == false -> DashboardHeadline.Unavailable
        verdict != CoreDiagnosticVerdict.PROVEN -> DashboardHeadline.Incomplete
        noTargets -> DashboardHeadline.Ready
        else -> DashboardHeadline.Hidden
    }

// A failed removal is still actionable after the last target goes away.
internal val CoreDashboardData.showPorts: Boolean
    get() = ports == CorePortsHealth.Failed || (portsTargets ?: 0) > 0

private val CoreDashboardData.portsNeedAttention: Boolean
    get() = showPorts && ports != CorePortsHealth.Applied

// A partial hook mask alone is structural detail. A failed feature and
// observed leaks are surfaced independently, as specified by RFC 0008.
internal fun Setup?.readyForDashboard(): Boolean = this == Setup.SETUP_READY || this == Setup.PARTIAL_HOOKS

internal enum class LayerTone { Success, Warning, Error, Neutral }

internal data class LayerDisplay(
    @StringRes val label: Int,
    val tone: LayerTone = LayerTone.Warning,
)

/** Render Core's measured verdict only for a ready component. A diagnostic
 * worker can finish one layer before an unrelated collector times out. */
internal fun measuredLayer(
    verdict: CoreDiagnosticVerdict?,
    phase: CoreAssessmentPhase?,
    auto: Boolean = false,
    hooks: CoreZygiskHookStatus? = null,
): LayerDisplay =
    when {
        verdict == CoreDiagnosticVerdict.LEAKED -> {
            LayerDisplay(R.string.dashboard_leak, LayerTone.Error)
        }

        hooks == CoreZygiskHookStatus.FAILED -> {
            LayerDisplay(R.string.dashboard_zygisk_failed, LayerTone.Error)
        }

        phase == CoreAssessmentPhase.RUNNING -> {
            LayerDisplay(R.string.dashboard_hero_checking_title, LayerTone.Neutral)
        }

        verdict == CoreDiagnosticVerdict.PROVEN -> {
            LayerDisplay(if (auto) R.string.dashboard_layer_ok_auto else R.string.dashboard_layer_ok, LayerTone.Success)
        }

        else -> {
            LayerDisplay(R.string.dashboard_protection_not_verified, LayerTone.Neutral)
        }
    }

internal fun workerHookLabel(status: CoreZygiskHookStatus): Int =
    when (status) {
        CoreZygiskHookStatus.MISSING -> R.string.dashboard_zygisk_missing
        CoreZygiskHookStatus.FAILED -> R.string.dashboard_zygisk_failed
        CoreZygiskHookStatus.PARTIAL -> R.string.dashboard_zygisk_partial
        CoreZygiskHookStatus.INSTALLED -> R.string.dashboard_zygisk_installed
    }
