package dev.okhsunrog.vpnhide

import uniffi.vpnhide_core_ffi.CoreSaveReply

/** Evidence reported by core; the app never dispatches these phases. */
internal enum class ConfigPhase { Persist, Secret, Cleanup, Native, Ports, Maintenance }

internal enum class PhaseOutcome { NotAttempted, Running, Confirmed, FailedKnown, Unknown }

internal enum class OperationSource { Ui, Bridge, System }

internal data class ConfigOperationResult(
    val id: Long,
    val phases: Map<ConfigPhase, PhaseOutcome>,
    val failure: TransitionFailure? = null,
    val conflicts: Set<ConfigField> = emptySet(),
    val draftPending: Boolean = false,
    val save: CoreSaveReply.Saved? = null,
)
