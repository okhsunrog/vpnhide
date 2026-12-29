package dev.okhsunrog.vpnhide

import uniffi.vpnhide_core_ffi.CoreRemovalResult
import uniffi.vpnhide_core_ffi.CoreSaveReply

/** Evidence reported by core; the app never dispatches these phases. */
internal enum class ConfigPhase { Persist, Secret, Cleanup, Native, Ports, Maintenance }

internal enum class PhaseOutcome { NotAttempted, Running, Confirmed, FailedKnown, Unknown }

internal enum class OperationSource { Ui, Bridge, System }

/** A direct reply never implies that Core ran a journal phase. */
internal sealed interface ConfigCompletion {
    /** The fresh comparison produced no edits and sent no command to Core. */
    data object Unchanged : ConfigCompletion

    data object NoReply : ConfigCompletion

    data class Removal(
        val result: CoreRemovalResult,
    ) : ConfigCompletion

    data class Direct(
        val reply: CoreSaveReply,
    ) : ConfigCompletion

    data class Command(
        val phases: Map<ConfigPhase, PhaseOutcome>,
    ) : ConfigCompletion
}

internal data class ConfigOperationResult(
    val id: Long,
    val completion: ConfigCompletion,
    val failure: TransitionFailure? = null,
    val conflicts: Set<ConfigField> = emptySet(),
    val draftPending: Boolean = false,
) {
    val phases: Map<ConfigPhase, PhaseOutcome>
        get() = (completion as? ConfigCompletion.Command)?.phases.orEmpty()

    val save: CoreSaveReply.Saved?
        get() = (completion as? ConfigCompletion.Direct)?.reply as? CoreSaveReply.Saved

    val settingsChanged: Boolean
        get() = save?.settingsChanged ?: (phases[ConfigPhase.Persist] == PhaseOutcome.Confirmed)

    val settingsConfirmed: Boolean
        get() = save != null || settingsChanged
}
