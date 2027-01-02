package dev.okhsunrog.vpnhide.diagnostics

import androidx.annotation.StringRes
import dev.okhsunrog.vpnhide.HelpArticle
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.showPathReboot
import uniffi.vpnhide_core_ffi.CoreAddressCheck
import uniffi.vpnhide_core_ffi.CoreAddressVector
import uniffi.vpnhide_core_ffi.CoreApplicability
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreCoverageReason
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticReader
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict
import uniffi.vpnhide_core_ffi.CoreNativeReadActor
import uniffi.vpnhide_core_ffi.CoreScopedAddressResult
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason
import uniffi.vpnhide_core_ffi.CoreRequiredCheck as Check

/** Presentation counts only. Core owns applicability and the verdict. */
internal data class DiagnosticTally(
    val proven: Int,
    val leaked: Int,
    val unverified: Int,
) {
    val total get() = proven + leaked + unverified
}

internal fun CoreDiagnosticAssessment.tally() =
    DiagnosticTally(
        checks.count { it.outcome == CoreCheckOutcome.Proven },
        checks.count { it.outcome == CoreCheckOutcome.Leaked },
        checks.count { it.outcome is CoreCheckOutcome.Unverified },
    )

/** A size discrepancy can disclose a record even when the list itself passed.
 * Only explain the leak Core reported for this reader in this run. */
internal fun CoreCheckAssessment.hasAddressSizeMismatch(addresses: CoreScopedAddressResult?): Boolean {
    if (check != Check.IOCTL_ADDRESSES || outcome != CoreCheckOutcome.Leaked || addresses == null) return false
    return addresses.leaked.any { entry ->
        val reader =
            when (entry.actor) {
                CoreNativeReadActor.LIBC -> CoreDiagnosticReader.LIBC
                CoreNativeReadActor.SYSCALL -> CoreDiagnosticReader.SYSCALL
            }
        entry.vector == CoreAddressVector.IFCONF_SIZE &&
            CoreAddressCheck(entry.actor, CoreAddressVector.IFCONF_DATA) in addresses.proven &&
            coverage.any { it.reader == reader && it.applicability == CoreApplicability.Expected }
    }
}

/** Presentation only. Core owns the outcome, including whether a denial counts as a pass. */
internal enum class CheckStatus(
    @StringRes val title: Int,
    @StringRes val explanation: Int,
) {
    Hidden(R.string.autonomous_verified, R.string.check_hidden_explanation),
    System(R.string.autonomous_system_protected, R.string.check_system_explanation),
    Leak(R.string.diag_status_leak, R.string.check_leak_explanation),
    Pending(R.string.check_pending, R.string.check_pending_explanation),
    Unverified(R.string.check_unverified, R.string.check_unverified_explanation),
    Skipped(R.string.check_skipped, R.string.check_skipped_explanation),
    Inapplicable(R.string.autonomous_not_applicable, R.string.check_inapplicable_explanation),
}

internal fun CoreCheckAssessment.displayStatus(running: Boolean): CheckStatus =
    when (val result = outcome) {
        CoreCheckOutcome.Leaked -> {
            CheckStatus.Leak
        }

        CoreCheckOutcome.Proven -> {
            if (androidAccessDenied) CheckStatus.System else CheckStatus.Hidden
        }

        is CoreCheckOutcome.Unverified -> {
            if (running && result.reason == CoreUnverifiedReason.AwaitingEvidence) CheckStatus.Pending else CheckStatus.Unverified
        }

        is CoreCheckOutcome.OutsideScope -> {
            CheckStatus.Skipped
        }

        is CoreCheckOutcome.NotApplicable -> {
            CheckStatus.Inapplicable
        }
    }

/** Hide only whole checks for switched-off features. Keep the publication intact for export. */
internal fun CoreDiagnosticAssessment.visibleChecks(): List<CoreCheckAssessment> =
    checks.filterNot { it.exclusion == CoreCoverageReason.FeatureDisabled }

/** A passing subset can still be missing a whole layer. Platform limits need no setup warning. */
internal fun CoreDiagnosticAssessment.missingComponents(): List<CoreCoverageReason> =
    checks.mapNotNull { it.exclusion }.distinct().filter {
        it == CoreCoverageReason.NativeBackendAbsent ||
            it == CoreCoverageReason.FrameworkAbsent ||
            it == CoreCoverageReason.FrameworkDisabled
    }

internal val CoreCheckAssessment.exclusion: CoreCoverageReason?
    get() =
        when (val result = outcome) {
            is CoreCheckOutcome.OutsideScope -> result.reason
            is CoreCheckOutcome.NotApplicable -> result.reason
            CoreCheckOutcome.Proven, CoreCheckOutcome.Leaked, is CoreCheckOutcome.Unverified -> null
        }

// An included check can still have an excluded reader, e.g. a direct syscall on Zygisk.
internal fun CoreCheckAssessment.coverageNotes(): List<CoreCoverageReason> =
    (
        listOfNotNull(exclusion) +
            coverage.mapNotNull { entry ->
                when (val scope = entry.applicability) {
                    CoreApplicability.Expected -> null
                    is CoreApplicability.OutsideScope -> scope.reason
                    is CoreApplicability.NotApplicable -> scope.reason
                }
            }
    ).distinct()

internal data class CheckGuide(
    @StringRes val title: Int,
    @StringRes val purpose: Int,
)

@Suppress("CyclomaticComplexMethod") // Require a title and explanation for every check Core can publish.
internal fun Check.guide(): CheckGuide =
    when (this) {
        Check.IOCTL_FLAGS -> CheckGuide(R.string.autonomous_vector_flags, R.string.check_purpose_flags)
        Check.IOCTL_MTU -> CheckGuide(R.string.autonomous_vector_mtu, R.string.check_purpose_mtu)
        Check.GETIFADDRS -> CheckGuide(R.string.autonomous_vector_ifaddrs, R.string.check_purpose_ifaddrs)
        Check.NETLINK_LINKS -> CheckGuide(R.string.autonomous_vector_links, R.string.check_purpose_links)
        Check.IOCTL_ADDRESSES -> CheckGuide(R.string.autonomous_vector_ioctl_addresses, R.string.check_purpose_ioctl_addresses)
        Check.BIND_TO_DEVICE -> CheckGuide(R.string.autonomous_vector_bind, R.string.check_purpose_bind)
        Check.NETLINK_ADDRESSES -> CheckGuide(R.string.autonomous_vector_addresses, R.string.check_purpose_addresses)
        Check.NETLINK_ROUTES -> CheckGuide(R.string.autonomous_vector_routes, R.string.check_purpose_routes)
        Check.NETLINK_RULES -> CheckGuide(R.string.autonomous_vector_rules, R.string.check_purpose_rules)
        Check.PROC_ROUTES -> CheckGuide(R.string.autonomous_vector_proc_routes, R.string.check_purpose_proc_routes)
        Check.PROC_INTERFACES -> CheckGuide(R.string.autonomous_vector_proc_interfaces, R.string.check_purpose_proc_interfaces)
        Check.SYS_INTERFACES -> CheckGuide(R.string.autonomous_vector_sys_interfaces, R.string.check_purpose_sys_interfaces)
        Check.FRAMEWORK_NETWORKS -> CheckGuide(R.string.autonomous_vector_networks, R.string.check_purpose_networks)
        Check.FRAMEWORK_DEFAULT_NETWORK -> CheckGuide(R.string.autonomous_vector_default, R.string.check_purpose_default)
        Check.FRAMEWORK_CAPABILITIES -> CheckGuide(R.string.autonomous_vector_capabilities, R.string.check_purpose_capabilities)
        Check.FRAMEWORK_LINK_PROPERTIES -> CheckGuide(R.string.autonomous_vector_properties, R.string.check_purpose_properties)
        Check.FRAMEWORK_LEGACY_INFO -> CheckGuide(R.string.autonomous_vector_legacy, R.string.check_purpose_legacy)
        Check.FRAMEWORK_CALLBACKS -> CheckGuide(R.string.autonomous_vector_callbacks, R.string.check_purpose_callbacks)
        Check.FRAMEWORK_PENDING_INTENT -> CheckGuide(R.string.autonomous_vector_pending_intent, R.string.check_purpose_pending_intent)
        Check.PACKAGE_VISIBILITY -> CheckGuide(R.string.autonomous_vector_packages, R.string.check_purpose_packages)
        Check.PORTS -> CheckGuide(R.string.autonomous_vector_ports, R.string.check_purpose_ports)
        Check.FILESYSTEM -> CheckGuide(R.string.autonomous_vector_filesystem, R.string.check_purpose_filesystem)
    }

internal fun CoreCheckAssessment.helpArticle(): String =
    when (exclusion) {
        CoreCoverageReason.NativeBackendAbsent -> HelpArticle.CHOOSING_NATIVE
        CoreCoverageReason.FrameworkAbsent, CoreCoverageReason.FrameworkDisabled -> HelpArticle.FIRST_INSTALL
        CoreCoverageReason.FeatureDisabled -> HelpArticle.EXPERIMENTAL_PROTECTION
        CoreCoverageReason.DirectSyscallBypassesZygisk -> HelpArticle.ZYGISK_INSTALL
        is CoreCoverageReason.AndroidApiBelow -> HelpArticle.CHECK_RESULT_MEANINGS
        null -> includedArticle()
    }

private fun CoreCheckAssessment.includedArticle(): String =
    when {
        outcome is CoreCheckOutcome.Unverified || androidAccessDenied -> HelpArticle.CHECK_RESULT_MEANINGS
        CoreCoverageReason.DirectSyscallBypassesZygisk in coverageNotes() -> HelpArticle.ZYGISK_INSTALL
        check == Check.SYS_INTERFACES || check == Check.FILESYSTEM -> HelpArticle.EXPERIMENTAL_PROTECTION
        check == Check.PORTS -> HelpArticle.PORTS
        check == Check.PACKAGE_VISIBILITY -> HelpArticle.CONFIGURE_HIDING
        coverage.any { it.reader == CoreDiagnosticReader.ANDROID_FRAMEWORK } -> HelpArticle.SELF_TEST
        else -> HelpArticle.DETECTION_VECTORS
    }

internal enum class CheckSummary(
    @StringRes val title: Int,
    @StringRes val explanation: Int,
) {
    Starting(R.string.check_starting, R.string.check_starting_explanation),
    Running(R.string.autonomous_running, R.string.check_pending_explanation),
    Previous(R.string.autonomous_history, R.string.check_history_explanation),
    Unavailable(R.string.autonomous_unavailable, R.string.check_unavailable_explanation),
    Interrupted(R.string.check_interrupted, R.string.check_unverified_explanation),
    PendingPaths(R.string.check_paths_visible, R.string.check_paths_pending),
    Leak(R.string.autonomous_leaks, R.string.check_leak_explanation),
    Passed(R.string.autonomous_all_verified, R.string.check_passed_explanation),
    Incomplete(R.string.autonomous_incomplete, R.string.check_unverified_explanation),
}

internal fun AutonomousDiagnosticSnapshot.summary(): CheckSummary =
    when {
        !current && run != null -> {
            CheckSummary.Previous
        }

        availability == AutonomousAvailability.Initializing || availability == AutonomousAvailability.NoRun -> {
            CheckSummary.Starting
        }

        !current -> {
            CheckSummary.Unavailable
        }

        assessment?.verdict == CoreDiagnosticVerdict.LEAKED -> {
            val paths =
                sources.core.state
                    ?.nativeStatus
                    ?.filesystem
            if (paths?.showPathReboot(assessment) == true) CheckSummary.PendingPaths else CheckSummary.Leak
        }

        assessment?.phase == CoreAssessmentPhase.RUNNING -> {
            CheckSummary.Running
        }

        assessment?.phase != CoreAssessmentPhase.FINISHED || assessment.cleanupConfirmed == false -> {
            CheckSummary.Interrupted
        }

        assessment.verdict == CoreDiagnosticVerdict.PROVEN -> {
            CheckSummary.Passed
        }

        else -> {
            CheckSummary.Incomplete
        }
    }
