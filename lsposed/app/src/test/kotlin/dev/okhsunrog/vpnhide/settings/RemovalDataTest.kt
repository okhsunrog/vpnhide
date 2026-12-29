package dev.okhsunrog.vpnhide.settings

import dev.okhsunrog.vpnhide.CanonicalWriteResult
import dev.okhsunrog.vpnhide.ConfigCompletion
import dev.okhsunrog.vpnhide.ConfigCoordinatorView
import dev.okhsunrog.vpnhide.ConfigOperationResult
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.TransitionFailure
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreRecoveryAccess
import uniffi.vpnhide_core_ffi.CoreRemovalResult

class RemovalDataTest {
    private val ready = ConfigCoordinatorView(coreCurrent = true, recovery = CoreRecoveryAccess(null, null, null, null, null))

    @Test
    fun `a reset that defers disabling interface paths needs a device reboot`() {
        assertEquals(R.string.reset_rules_reboot, resetRulesMessage(FilesystemHidingStatus.PendingDisable))
        assertEquals(R.string.reset_rules_done, resetRulesMessage(FilesystemHidingStatus.Disabled))
        assertEquals(R.string.reset_rules_done, resetRulesMessage(FilesystemHidingStatus.Unavailable))
    }

    @Test
    fun `live kernel driver and active Java do not require a different kernel or provider`() {
        assertEquals(R.string.reset_warning, removalPrompt(ready, null, checking = true).message)
        assertEquals(RemovalAction.Checking, removalPrompt(ready, null, checking = true).action)
        assertEquals(RemovalAction.Confirm, removalPrompt(ready, null).action)
        assertEquals(RemovalAction.Close, removalPrompt(ready.copy(coreCurrent = false), null).action)
        assertEquals(R.string.reset_capture_active, removalPrompt(ready.copy(activeCaptures = 1), null).message)
        assertEquals(RemovalAction.Close, removalPrompt(ready.copy(recovery = null), null).action)
        assertEquals(RemovalAction.Close, removalPrompt(ready.copy(operations = setOf(1L)), null).action)
        val pending = ready.copy(recovery = ready.recovery?.copy(fullReset = "maintenance_active"))
        assertEquals(R.string.reset_busy, removalPrompt(pending, null).message)
    }

    @Test
    fun `only confirmed removal permits opening Android uninstall`() {
        for (result in CoreRemovalResult.entries) {
            val reply = CanonicalWriteResult(0, "", ConfigOperationResult(1, ConfigCompletion.Removal(result)))
            val expected = if (result == CoreRemovalResult.PENDING_REBOOT) RemovalAction.UninstallApk else RemovalAction.Close
            assertEquals(expected, removalPrompt(ready, reply).action)
        }
        val conflict = ConfigOperationResult(3, ConfigCompletion.NoReply, TransitionFailure.UiEditConflict)
        assertEquals(R.string.config_ui_conflict, removalPrompt(ready, CanonicalWriteResult(-1, "", conflict)).message)
        assertEquals(R.string.reset_unknown, removalPrompt(ready, CanonicalWriteResult(-1, "")).message)
        assertEquals(RemovalAction.Close, removalPrompt(ready, CanonicalWriteResult(0, "")).action)
    }
}
