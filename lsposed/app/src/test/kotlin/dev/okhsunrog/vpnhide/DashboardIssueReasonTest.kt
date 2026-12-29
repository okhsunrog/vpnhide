package dev.okhsunrog.vpnhide

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DashboardIssueReasonTest {
    @Test
    fun `version reason and parameters survive localized wording changes`() {
        val issue = DashboardIssue.LsposedVersionMismatch("1.2.0", "1.3.0", degraded = false)
        val reason = issue.toReason()
        assertEquals("lsposed_version_mismatch", reason.kind)
        assertEquals(
            mapOf("component" to "lsposed", "runningVersion" to "1.2.0", "appVersion" to "1.3.0", "degraded" to "false"),
            reason.parameters,
        )
        val english = DashboardMessage(DashboardMessageSeverity.WARNING, "Update module", reason = reason, presentationLanguage = "en")
        val russian = english.copy(text = "Обновите модуль", presentationLanguage = "ru")
        assertEquals(english.reason, russian.reason)
        assertTrue(Json.encodeToString(russian).contains("lsposed_version_mismatch"))
    }

    @Test
    fun `hook and profile reasons retain structured counts`() {
        assertEquals(mapOf("count" to "3"), DashboardIssue.InstalledInMultipleProfiles(3).toReason().parameters)
        assertEquals("lsposed_config_unreadable", DashboardIssue.LsposedConfigUnreadable.toReason().kind)
    }
}
