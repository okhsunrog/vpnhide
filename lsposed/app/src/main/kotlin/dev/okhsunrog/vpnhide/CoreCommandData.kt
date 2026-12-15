package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.core.CoreRootEffect
import uniffi.vpnhide_core_ffi.CoreCommand

/** Select a specialized command. Without one, the coordinator saves the field batch directly. */
internal fun coreCommand(
    base: Long,
    mutation: CanonicalMutation,
    intent: PreparedConfigIntent,
): CoreCommand? {
    require(mutation.coupledEffects.size <= 1) { "A user action maps to one core command" }
    val revision = base.toULong()
    return when (val effect = mutation.coupledEffects.singleOrNull()) {
        is CoreRootEffect.SetSuperkey -> {
            require(intent.edits.all { it is CanonicalEdit.Toggle && it.field == CanonicalToggle.RememberSuperkey })
            CoreCommand.SetSuperkey(revision, intent.candidate.settings.rememberSuperkey, effect.superkey)
        }

        CoreRootEffect.ClearSuperkey -> {
            require(intent.edits.all { it is CanonicalEdit.Toggle && it.field == CanonicalToggle.RememberSuperkey })
            CoreCommand.ClearSuperkey(revision)
        }

        CoreRootEffect.FullReset -> {
            require(mutation.removesCanonical && intent.edits.isEmpty())
            CoreCommand.FullReset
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
            CoreCommand.PrepareSelfTargets(revision)
        }

        CoreRootEffect.DeleteLegacyConfig -> {
            if (intent.edits.isEmpty()) CoreCommand.CleanupLegacy else CoreCommand.Import(revision, intent.candidate.toCore(), true)
        }

        null -> {
            when {
                intent.edits.any { it is CanonicalEdit.Replace } -> CoreCommand.Import(revision, intent.candidate.toCore(), false)
                intent.edits.isEmpty() && mutation.forceActivation -> CoreCommand.Repair(revision)
                else -> null
            }
        }
    }
}

/** These device-local effects carry no canonical edit or activation request. */
private fun requireEffectOnlyMutation(
    mutation: CanonicalMutation,
    intent: PreparedConfigIntent,
) {
    require(intent.edits.isEmpty() && !mutation.removesCanonical && !mutation.forceActivation)
}
