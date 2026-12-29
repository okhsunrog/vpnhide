package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.core.CoreRootEffect
import uniffi.vpnhide_core_ffi.CoreCommand
import uniffi.vpnhide_core_ffi.CoreReconcileAction
import uniffi.vpnhide_core_ffi.previewPolicyReset

internal sealed interface CoreWrite {
    data object Fields : CoreWrite

    data object RemoveVpnHide : CoreWrite

    data class Reconcile(
        val action: CoreReconcileAction,
    ) : CoreWrite

    data class Durable(
        val command: CoreCommand,
    ) : CoreWrite
}

internal fun coreWrite(
    base: Long,
    mutation: CanonicalMutation,
    intent: PreparedConfigIntent,
): CoreWrite {
    require(mutation.coupledEffects.size <= 1) { "A user action maps to one core command" }
    val revision = base.toULong()
    val command =
        when (val effect = mutation.coupledEffects.singleOrNull()) {
            is CoreRootEffect.SetSuperkey -> {
                require(intent.edits.all { it is CanonicalEdit.Toggle && it.field == CanonicalToggle.RememberSuperkey })
                CoreCommand.SetSuperkey(revision, intent.candidate.settings.rememberSuperkey, effect.superkey)
            }

            CoreRootEffect.ClearSuperkey -> {
                require(intent.edits.all { it is CanonicalEdit.Toggle && it.field == CanonicalToggle.RememberSuperkey })
                CoreCommand.ClearSuperkey(revision)
            }

            CoreRootEffect.ResetRules -> {
                requireEffectOnlyMutation(mutation, intent)
                require(mutation.protectAllDrafts)
                CoreCommand.Import(revision, previewPolicyReset(intent.candidate.toCore()), false)
            }

            CoreRootEffect.RemoveVpnHide -> {
                require(mutation.removesCanonical)
                require(mutation.protectAllDrafts)
                require(mutation.edits.isEmpty())
                require(intent.edits.isEmpty())
                return CoreWrite.RemoveVpnHide
            }

            is CoreRootEffect.MigrateLegacy -> {
                CoreCommand.MigrateLegacy(revision, effect.mode)
            }

            is CoreRootEffect.AcknowledgeBackendOffer -> {
                requireEffectOnlyMutation(mutation, intent)
                CoreCommand.AcknowledgeBackendOffer(revision, effect.sourceCommit, effect.keep)
            }

            is CoreRootEffect.StageBackendChoice -> {
                requireEffectOnlyMutation(mutation, intent)
                CoreCommand.StageBackendChoice(revision, effect.request)
            }

            CoreRootEffect.PrepareSelfTargets -> {
                require(mutation.edits.isEmpty())
                return CoreWrite.Reconcile(CoreReconcileAction.PREPARE_SELF_TARGETS)
            }

            CoreRootEffect.DeleteLegacyConfig -> {
                if (intent.edits.isEmpty()) CoreCommand.CleanupLegacy else CoreCommand.Import(revision, intent.candidate.toCore(), true)
            }

            null -> {
                when {
                    intent.edits.any { it is CanonicalEdit.Replace } -> CoreCommand.Import(revision, intent.candidate.toCore(), false)
                    intent.edits.isEmpty() && mutation.forceActivation -> return CoreWrite.Reconcile(CoreReconcileAction.REPAIR)
                    else -> return CoreWrite.Fields
                }
            }
        }
    return CoreWrite.Durable(command)
}

/** These device-local effects carry no canonical edit or activation request. */
private fun requireEffectOnlyMutation(
    mutation: CanonicalMutation,
    intent: PreparedConfigIntent,
) {
    require(intent.edits.isEmpty() && !mutation.removesCanonical && !mutation.forceActivation)
}
