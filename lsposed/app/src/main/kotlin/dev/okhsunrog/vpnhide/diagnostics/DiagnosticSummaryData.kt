package dev.okhsunrog.vpnhide.diagnostics

import androidx.annotation.StringRes
import dev.okhsunrog.vpnhide.R
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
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

@StringRes
internal fun CoreCheckAssessment.statusLabel(): Int =
    when (val result = outcome) {
        CoreCheckOutcome.Leaked -> {
            R.string.diag_status_leak
        }

        CoreCheckOutcome.Proven -> {
            when {
                !androidAccessDenied -> R.string.autonomous_verified
                check == CoreRequiredCheck.BIND_TO_DEVICE -> R.string.autonomous_blocked_by_android
                else -> R.string.autonomous_kernel_verified
            }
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
