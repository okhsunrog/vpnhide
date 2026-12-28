package dev.okhsunrog.vpnhide.diagnostics

import androidx.annotation.StringRes
import dev.okhsunrog.vpnhide.R
import uniffi.vpnhide_core_ffi.CoreAddressCheck
import uniffi.vpnhide_core_ffi.CoreAddressVector
import uniffi.vpnhide_core_ffi.CoreApplicability
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticReader
import uniffi.vpnhide_core_ffi.CoreNativeReadActor
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreScopedAddressResult
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason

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
    if (check != CoreRequiredCheck.IOCTL_ADDRESSES || outcome != CoreCheckOutcome.Leaked || addresses == null) return false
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

@StringRes
internal fun CoreCheckAssessment.statusLabel(): Int =
    when (val result = outcome) {
        CoreCheckOutcome.Leaked -> {
            R.string.diag_status_leak
        }

        CoreCheckOutcome.Proven -> {
            if (androidAccessDenied) R.string.autonomous_blocked_by_android else R.string.autonomous_verified
        }

        is CoreCheckOutcome.Unverified -> {
            if (result.reason == CoreUnverifiedReason.AndroidAccessDenied) {
                R.string.autonomous_blocked_by_android
            } else {
                R.string.dashboard_protection_not_verified
            }
        }

        is CoreCheckOutcome.OutsideScope -> {
            R.string.autonomous_outside_scope
        }

        is CoreCheckOutcome.NotApplicable -> {
            R.string.autonomous_not_applicable
        }
    }
