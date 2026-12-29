package dev.okhsunrog.vpnhide.settings

import dev.okhsunrog.vpnhide.CanonicalMutation
import dev.okhsunrog.vpnhide.CanonicalWriteResult
import dev.okhsunrog.vpnhide.ConfigCompletion
import dev.okhsunrog.vpnhide.ConfigCoordinatorView
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.TransitionFailure
import dev.okhsunrog.vpnhide.core.CoreRootEffect
import uniffi.vpnhide_core_ffi.CoreRemovalResult

internal fun removalMutation() =
    CanonicalMutation(
        emptyList(),
        protectAllDrafts = true,
        removesCanonical = true,
        coupledEffects = listOf(CoreRootEffect.RemoveVpnHide),
    )

internal fun resetRulesMessage(paths: FilesystemHidingStatus): Int =
    if (paths == FilesystemHidingStatus.PendingDisable) R.string.reset_rules_reboot else R.string.reset_rules_done

internal enum class RemovalAction { Confirm, Checking, Wait, UninstallApk, Close }

internal data class RemovalPrompt(
    val message: Int,
    val action: RemovalAction = RemovalAction.Close,
)

internal fun removalPrompt(
    view: ConfigCoordinatorView,
    reply: CanonicalWriteResult?,
    checking: Boolean = false,
): RemovalPrompt {
    if (reply != null) {
        val operation = reply.operation
        val outcome = (operation?.completion as? ConfigCompletion.Removal)?.result
        return when {
            outcome != null -> removalResult(outcome)
            operation?.failure == TransitionFailure.UiEditConflict -> RemovalPrompt(R.string.config_ui_conflict)
            else -> RemovalPrompt(R.string.reset_unknown)
        }
    }
    return when {
        !view.coreCurrent -> RemovalPrompt(R.string.reset_requires_core)
        view.activeCaptures > 0 -> RemovalPrompt(R.string.reset_capture_active)
        view.operations.isNotEmpty() || view.recovery == null || view.recovery.fullReset != null -> RemovalPrompt(R.string.reset_busy)
        checking -> RemovalPrompt(R.string.reset_warning, RemovalAction.Checking)
        else -> RemovalPrompt(R.string.reset_warning, RemovalAction.Confirm)
    }
}

private fun removalResult(result: CoreRemovalResult) =
    when (result) {
        CoreRemovalResult.PENDING_REBOOT -> RemovalPrompt(R.string.reset_done_body, RemovalAction.UninstallApk)
        CoreRemovalResult.BUSY -> RemovalPrompt(R.string.reset_busy)
        CoreRemovalResult.CHANGED -> RemovalPrompt(R.string.reset_changed)
        CoreRemovalResult.PENDING_UPDATE -> RemovalPrompt(R.string.reset_pending_update)
        CoreRemovalResult.LEGACY_MODULES -> RemovalPrompt(R.string.reset_legacy)
        CoreRemovalResult.UNVERIFIED_INSTALL -> RemovalPrompt(R.string.reset_installation)
        CoreRemovalResult.CLEANUP_FAILED -> RemovalPrompt(R.string.reset_failed_body)
        CoreRemovalResult.NOT_SCHEDULED -> RemovalPrompt(R.string.reset_not_scheduled)
        CoreRemovalResult.INCOMPLETE -> RemovalPrompt(R.string.reset_incomplete)
    }
