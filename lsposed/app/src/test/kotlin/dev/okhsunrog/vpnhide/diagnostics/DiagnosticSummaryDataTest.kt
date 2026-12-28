package dev.okhsunrog.vpnhide.diagnostics

import dev.okhsunrog.vpnhide.R
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreCoverageReason
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason

class DiagnosticSummaryDataTest {
    private val bind = CoreCheckAssessment(CoreRequiredCheck.BIND_TO_DEVICE, CoreCheckOutcome.Proven, true, emptyList())

    @Test fun `qualified Android restrictions keep the platform explanation on every affected row`() {
        for (check in listOf(
            CoreRequiredCheck.BIND_TO_DEVICE,
            CoreRequiredCheck.NETLINK_LINKS,
            CoreRequiredCheck.PROC_INTERFACES,
            CoreRequiredCheck.PROC_ROUTES,
        )) {
            assertEquals(R.string.autonomous_blocked_by_android, bind.copy(check = check).statusLabel())
        }
        assertEquals(R.string.autonomous_verified, bind.copy(androidAccessDenied = false).statusLabel())
        assertEquals(R.string.diag_status_leak, bind.copy(outcome = CoreCheckOutcome.Leaked).statusLabel())
    }

    @Test fun `tally excludes out of scope and inapplicable checks but keeps unverified rows`() {
        val rows =
            listOf(
                bind,
                bind.copy(outcome = CoreCheckOutcome.Leaked),
                bind.copy(outcome = CoreCheckOutcome.Unverified(CoreUnverifiedReason.AndroidAccessDenied)),
                bind.copy(outcome = CoreCheckOutcome.OutsideScope(CoreCoverageReason.NativeBackendAbsent)),
                bind.copy(outcome = CoreCheckOutcome.NotApplicable(CoreCoverageReason.FeatureDisabled)),
            )
        val measurement =
            CoreDiagnosticAssessment(
                CoreAssessmentPhase.FINISHED,
                rows,
                CoreDiagnosticVerdict.LEAKED,
                emptyList(),
                emptyList(),
                emptyList(),
                null,
                null,
            )
        assertEquals(DiagnosticTally(1, 1, 1), measurement.tally())
        assertEquals(3, measurement.tally().total)
    }
}
