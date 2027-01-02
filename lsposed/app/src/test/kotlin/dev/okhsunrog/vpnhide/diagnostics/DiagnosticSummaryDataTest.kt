package dev.okhsunrog.vpnhide.diagnostics

import dev.okhsunrog.vpnhide.HelpArticle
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
            assertEquals(CheckStatus.System, bind.copy(check = check).displayStatus(false))
        }
        assertEquals(CheckStatus.Hidden, bind.copy(androidAccessDenied = false).displayStatus(false))
        assertEquals(CheckStatus.Leak, bind.copy(outcome = CoreCheckOutcome.Leaked).displayStatus(false))
        val denied = bind.copy(outcome = CoreCheckOutcome.Unverified(CoreUnverifiedReason.AndroidAccessDenied))
        assertEquals(CheckStatus.Unverified, denied.displayStatus(false))
        assertEquals(HelpArticle.CHECK_RESULT_MEANINGS, denied.helpArticle())
        val pending = bind.copy(outcome = CoreCheckOutcome.Unverified(CoreUnverifiedReason.AwaitingEvidence))
        assertEquals(CheckStatus.Pending, pending.displayStatus(true))
        assertEquals(CheckStatus.Unverified, pending.displayStatus(false))
    }

    @Test fun `only disabled checks disappear from the list and the export keeps all rows`() {
        val optional = setOf(CoreRequiredCheck.SYS_INTERFACES, CoreRequiredCheck.FILESYSTEM)
        val off = CoreCheckOutcome.OutsideScope(CoreCoverageReason.FeatureDisabled)
        val rows =
            CoreRequiredCheck.entries.map { check ->
                val outcome = if (check in optional) off else CoreCheckOutcome.Proven
                CoreCheckAssessment(check, outcome, false, emptyList())
            }
        val run = assessment(rows)
        assertEquals(20, run.tally().total)
        assertTrue(run.missingComponents().isEmpty())
        assertEquals(CoreRequiredCheck.entries.filterNot { it in optional }, run.visibleChecks().map { it.check })
        assertEquals(22, run.toDiagnosticInfo().checks.size)
        assertEquals(2, run.toDiagnosticInfo().checks.count { it.outcome == "outside_scope" })
        val enabled = run.copy(checks = rows.map { it.copy(outcome = CoreCheckOutcome.Proven) })
        assertEquals(22, enabled.visibleChecks().size)
        assertEquals(22, enabled.tally().total)
        for (row in enabled.visibleChecks().filter { it.check in optional }) {
            assertEquals(HelpArticle.EXPERIMENTAL_PROTECTION, row.helpArticle())
        }
    }

    @Test fun `an excluded Zygisk reader does not exclude the whole check`() {
        val direct = CoreCoverageReason.DirectSyscallBypassesZygisk
        val readers =
            listOf(
                CoreReaderCoverage(CoreDiagnosticReader.LIBC, CoreApplicability.Expected),
                CoreReaderCoverage(CoreDiagnosticReader.SYSCALL, CoreApplicability.OutsideScope(direct)),
            )
        val row = bind.copy(coverage = readers, androidAccessDenied = false)
        assertEquals(null, row.exclusion)
        assertEquals(CheckStatus.Hidden, row.displayStatus(false))
        assertEquals(listOf(row), assessment(listOf(row)).visibleChecks())
        assertTrue(assessment(listOf(row)).missingComponents().isEmpty())
        assertEquals(listOf(direct), row.coverageNotes())
        assertEquals(HelpArticle.ZYGISK_INSTALL, row.helpArticle())
    }

    @Test fun `missing components differ from an unsupported version of Android`() {
        val native = bind.copy(outcome = CoreCheckOutcome.OutsideScope(CoreCoverageReason.NativeBackendAbsent))
        val java = bind.copy(outcome = CoreCheckOutcome.OutsideScope(CoreCoverageReason.FrameworkDisabled))
        val old = bind.copy(outcome = CoreCheckOutcome.NotApplicable(CoreCoverageReason.AndroidApiBelow(31u)))
        val excluded = listOf(native, java, old)
        assertEquals(excluded, assessment(excluded).visibleChecks())
        assertEquals(0, assessment(excluded).tally().total)
        assertTrue(assessment(listOf(old)).missingComponents().isEmpty())
        val partial = assessment(excluded + java.copy(check = CoreRequiredCheck.FRAMEWORK_CALLBACKS) + bind)
        assertEquals(listOf(CoreCoverageReason.NativeBackendAbsent, CoreCoverageReason.FrameworkDisabled), partial.missingComponents())
        val absent = java.copy(outcome = CoreCheckOutcome.OutsideScope(CoreCoverageReason.FrameworkAbsent))
        assertEquals(listOf(CoreCoverageReason.FrameworkAbsent), assessment(listOf(absent)).missingComponents())
        assertEquals(CheckStatus.Skipped, native.displayStatus(false))
        assertEquals(HelpArticle.CHOOSING_NATIVE, native.helpArticle())
        assertEquals(HelpArticle.FIRST_INSTALL, java.helpArticle())
        assertEquals(CheckStatus.Inapplicable, old.displayStatus(false))
        assertEquals(HelpArticle.CHECK_RESULT_MEANINGS, old.helpArticle())
    }

    @Test fun `every check has its own title and explanation and an article`() {
        val guides = CoreRequiredCheck.entries.map { it.guide() }
        assertEquals(guides.size, guides.distinctBy { it.title }.size)
        assertEquals(guides.size, guides.distinctBy { it.purpose }.size)
        val passed = bind.copy(androidAccessDenied = false)
        val readings = listOf(CoreReaderCoverage(CoreDiagnosticReader.ANDROID_FRAMEWORK, CoreApplicability.Expected))
        assertTrue(CoreRequiredCheck.entries.all { passed.copy(check = it).helpArticle().isNotBlank() })
        assertEquals(HelpArticle.DETECTION_VECTORS, passed.helpArticle())
        assertEquals(HelpArticle.SELF_TEST, passed.copy(check = CoreRequiredCheck.FRAMEWORK_CALLBACKS, coverage = readings).helpArticle())
        assertEquals(HelpArticle.PORTS, passed.copy(check = CoreRequiredCheck.PORTS).helpArticle())
        assertEquals(HelpArticle.CONFIGURE_HIDING, passed.copy(check = CoreRequiredCheck.PACKAGE_VISIBILITY).helpArticle())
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
        val measurement = assessment(rows)
        assertEquals(DiagnosticTally(1, 1, 1), measurement.tally())
        assertEquals(3, measurement.tally().total)
        assertEquals(rows.dropLast(1), measurement.visibleChecks())
    }

    private fun assessment(rows: List<CoreCheckAssessment>) =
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
}
