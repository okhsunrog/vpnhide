package dev.okhsunrog.vpnhide.diagnostics

import dev.okhsunrog.vpnhide.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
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
import uniffi.vpnhide_core_ffi.CoreReaderCoverage
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreScopedAddressResult
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason

class DiagnosticSummaryDataTest {
    private val bind = CoreCheckAssessment(CoreRequiredCheck.BIND_TO_DEVICE, CoreCheckOutcome.Proven, true, emptyList())

    @Test fun `qualified Android restrictions keep the platform explanation on every affected row`() {
        for (check in listOf(
            CoreRequiredCheck.BIND_TO_DEVICE,
            CoreRequiredCheck.NETLINK_LINKS,
            CoreRequiredCheck.PROC_INTERFACES,
            CoreRequiredCheck.PROC_ROUTES,
            CoreRequiredCheck.FILESYSTEM,
            CoreRequiredCheck.SYS_INTERFACES,
        )) {
            assertEquals(R.string.autonomous_blocked_by_android, bind.copy(check = check).statusLabel())
        }
        assertEquals(R.string.autonomous_verified, bind.copy(androidAccessDenied = false).statusLabel())
        assertEquals(R.string.diag_status_leak, bind.copy(outcome = CoreCheckOutcome.Leaked).statusLabel())
    }

    @Test fun `address size detail requires matching data in the scope of the leaking row`() {
        val row =
            CoreCheckAssessment(
                CoreRequiredCheck.IOCTL_ADDRESSES,
                CoreCheckOutcome.Leaked,
                false,
                listOf(
                    CoreReaderCoverage(CoreDiagnosticReader.LIBC, CoreApplicability.Expected),
                    CoreReaderCoverage(
                        CoreDiagnosticReader.SYSCALL,
                        CoreApplicability.OutsideScope(CoreCoverageReason.DirectSyscallBypassesZygisk),
                    ),
                ),
            )
        val data = CoreAddressCheck(CoreNativeReadActor.LIBC, CoreAddressVector.IFCONF_DATA)
        val size = CoreAddressCheck(CoreNativeReadActor.LIBC, CoreAddressVector.IFCONF_SIZE)
        val result = CoreScopedAddressResult(listOf(data), listOf(size), emptyList())
        assertTrue(row.hasAddressSizeMismatch(result))
        assertFalse(row.hasAddressSizeMismatch(null))
        assertFalse(row.copy(check = CoreRequiredCheck.NETLINK_ADDRESSES).hasAddressSizeMismatch(result))
        assertFalse(row.copy(outcome = CoreCheckOutcome.Proven).hasAddressSizeMismatch(result))
        assertFalse(row.hasAddressSizeMismatch(result.copy(proven = emptyList())))
        assertFalse(row.hasAddressSizeMismatch(result.copy(leaked = listOf(data))))
        size.actor = CoreNativeReadActor.SYSCALL
        assertFalse(row.hasAddressSizeMismatch(result))
        data.actor = CoreNativeReadActor.SYSCALL
        assertFalse(row.hasAddressSizeMismatch(result))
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
                CoreDiagnosticVerdict.LEAKED,
                CoreDiagnosticVerdict.UNVERIFIED,
            )
        assertEquals(DiagnosticTally(1, 1, 1), measurement.tally())
        assertEquals(3, measurement.tally().total)
    }
}
