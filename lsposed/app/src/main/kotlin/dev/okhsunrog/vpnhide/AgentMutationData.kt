package dev.okhsunrog.vpnhide

import uniffi.vpnhide_core_ffi.CoreApplyState
import uniffi.vpnhide_core_ffi.CoreRestartScope

internal fun transitionFailureCode(failure: TransitionFailure): String = failure.name.replace(Regex("([a-z])([A-Z])"), "$1_$2").lowercase()

internal fun CanonicalWriteResult.toAgentMutationResult(restartTargets: Boolean = false): AgentMutationResult {
    val result = operation
    val changed = result?.phases?.get(ConfigPhase.Persist) == PhaseOutcome.Confirmed
    val failure = result?.failure?.let(::transitionFailureCode) ?: if (succeeded) null else output.ifBlank { "unavailable" }
    val save = result?.save
    val restart = (save?.native as? CoreApplyState.RestartRequired)?.scope
    return AgentMutationResult(
        ok = succeeded,
        changed = changed,
        targetRestartRecommended =
            restart == CoreRestartScope.TARGET_APPLICATIONS ||
                (restart == null && restartTargets && changed),
        delivery = policyDeliveryInfo(save?.native, save?.ports),
        message =
            when {
                failure == "ui_edit_conflict" -> {
                    "The operation overlaps unsaved UI edits. " +
                        "UI edits remain pending; see conflicts and phases for what already happened."
                }

                changed && failure != null -> {
                    "Settings saved. Check component delivery for the remaining problem."
                }

                succeeded -> {
                    "Requested configuration operation completed."
                }

                else -> {
                    "Configuration operation failed: $failure. See phases for confirmed and unattempted work."
                }
            },
        errorCode = failure,
        phases =
            result
                ?.phases
                ?.mapKeys {
                    it.key.name.lowercase()
                }?.mapValues {
                    it.value.name
                        .replace(Regex("([a-z])([A-Z])"), "$1_$2")
                        .lowercase()
                }.orEmpty(),
        conflicts = result?.conflicts?.map { it.segments }.orEmpty(),
        draftPending = result?.draftPending == true,
    )
}
