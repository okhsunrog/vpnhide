package dev.okhsunrog.vpnhide.diagnostics

import dev.okhsunrog.vpnhide.ConfigCoordinatorView
import dev.okhsunrog.vpnhide.CoreSessionUpdate
import dev.okhsunrog.vpnhide.ObservationClock
import dev.okhsunrog.vpnhide.ObservationState
import dev.okhsunrog.vpnhide.RootSnapshot
import dev.okhsunrog.vpnhide.currentObservationValue
import dev.okhsunrog.vpnhide.sameRootInputs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import uniffi.vpnhide_core_ffi.CoreApplicability
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreCoverageReason
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason

internal enum class AutonomousAvailability {
    Initializing,
    Offline,
    ProtocolSkew,
    ConfigUnjoined,
    NoRun,
    EpochMismatch,
    IncompletePublication,
    Published,
}

/** Accepted sources are provenance, never authority to launch another suite. */
internal data class AutonomousDiagnosticSources(
    val core: CoreSessionUpdate,
    val root: ObservationState<RootSnapshot>,
    val config: ConfigCoordinatorView,
)

internal data class AutonomousDiagnosticSnapshot(
    val revision: Long,
    val observedAt: Long,
    val sources: AutonomousDiagnosticSources,
    val availability: AutonomousAvailability,
    val run: AutonomousRunInfo?,
    val assessment: CoreDiagnosticAssessment?,
    val addressSizeMismatch: Boolean,
    val rootJoined: Boolean,
) {
    val rootSnapshot: RootSnapshot? get() = sources.root.lastGood?.value

    /** Freshness of this scoped report; it never means complete protection. */
    val current: Boolean get() = availability == AutonomousAvailability.Published && run?.stale == false

    fun includesRoot(root: RootSnapshot): Boolean =
        rootSnapshot?.let { it.generation >= root.generation && it.observationId >= root.observationId } == true
}

internal fun autonomousDiagnosticSnapshot(
    sources: AutonomousDiagnosticSources,
    revision: Long,
    now: Long,
): AutonomousDiagnosticSnapshot {
    val update = sources.core
    val state = update.state
    val run = state?.autonomousDiagnostics
    val availability =
        when {
            update.protocolSkew -> AutonomousAvailability.ProtocolSkew
            !update.current && state == null && update.sequence == 0L && update.failureDetail == null -> AutonomousAvailability.Initializing
            !update.current || state == null -> AutonomousAvailability.Offline
            !diagnosticConfigJoined(update, sources.config) -> AutonomousAvailability.ConfigUnjoined
            run == null -> AutonomousAvailability.NoRun
            run.coreEpoch.toLong() != state.epoch -> AutonomousAvailability.EpochMismatch
            state.autonomousAssessment == null -> AutonomousAvailability.IncompletePublication
            else -> AutonomousAvailability.Published
        }
    return AutonomousDiagnosticSnapshot(
        revision,
        now,
        sources,
        availability,
        run?.toDiagnosticInfo(),
        state?.autonomousAssessment?.retainedCopy(),
        state?.autonomousAssessment?.checks?.any { it.hasAddressSizeMismatch(run?.addresses) } == true,
        currentRootJoined(sources),
    )
}

private fun CoreDiagnosticAssessment.retainedCopy(): CoreDiagnosticAssessment =
    copy(
        checks =
            checks.map { row ->
                val outcome = row.outcome
                row.copy(
                    outcome =
                        when (outcome) {
                            is CoreCheckOutcome.Unverified -> CoreCheckOutcome.Unverified(outcome.reason.retainedCopy())
                            is CoreCheckOutcome.OutsideScope -> outcome.copy(reason = outcome.reason.retainedCopy())
                            is CoreCheckOutcome.NotApplicable -> outcome.copy(reason = outcome.reason.retainedCopy())
                            else -> outcome
                        },
                    coverage =
                        row.coverage.map { entry ->
                            entry.copy(applicability = entry.applicability.retainedCopy())
                        },
                )
            },
        nativeControls = nativeControls.toList(),
        frameworkControls = frameworkControls.toList(),
        reuseBlockers = reuseBlockers.toList(),
        failure = failure?.copy(),
    )

private fun CoreApplicability.retainedCopy(): CoreApplicability =
    when (this) {
        CoreApplicability.Expected -> this
        is CoreApplicability.OutsideScope -> copy(reason = reason.retainedCopy())
        is CoreApplicability.NotApplicable -> copy(reason = reason.retainedCopy())
    }

private fun CoreCoverageReason.retainedCopy(): CoreCoverageReason = if (this is CoreCoverageReason.AndroidApiBelow) copy() else this

private fun CoreUnverifiedReason.retainedCopy(): CoreUnverifiedReason =
    when (this) {
        is CoreUnverifiedReason.NativeControls -> copy(controls = controls.toList())
        is CoreUnverifiedReason.FrameworkControls -> copy(failures = failures.map { it.copy() })
        else -> this
    }

/** Config identity is independent of unrelated routing/publication cursor changes. */
private fun diagnosticConfigJoined(
    update: CoreSessionUpdate,
    config: ConfigCoordinatorView,
): Boolean {
    val state = update.state ?: return false
    if (!update.current || !config.coreCurrent || state.epoch != config.coreEpoch ||
        state.configRevision != config.desiredRevision
    ) {
        return false
    }
    return when (val canonical = state.canonical) {
        is dev.okhsunrog.vpnhide.RootCanonicalRead.Available -> canonical.config == config.confirmed
        dev.okhsunrog.vpnhide.RootCanonicalRead.Missing -> config.confirmed == null
        else -> false
    }
}

private fun currentRootJoined(sources: AutonomousDiagnosticSources): Boolean {
    val root = currentObservationValue(sources.root) ?: return false
    val update = sources.core
    val state = update.state ?: return false
    val rootState = root.core.state ?: return false
    // Compare only facts this heavy root projection actually consumed. Routing,
    // receipts and process telemetry have their own live Core publications.
    return update.current && root.core.current && rootState.epoch == state.epoch &&
        root.core.connectionGeneration == update.connectionGeneration &&
        rootState.configRevision == state.configRevision && coreInputsJoined(root, sources.config) &&
        rootState.sameRootInputs(state)
}

/** One publication owner; construction, reads and input changes perform no RPC. */
internal class AutonomousDiagnosticSnapshotOwner(
    scope: CoroutineScope,
    private val core: StateFlow<CoreSessionUpdate>,
    private val root: StateFlow<ObservationState<RootSnapshot>>,
    private val config: StateFlow<ConfigCoordinatorView>,
    private val clock: () -> Long = ObservationClock::now,
) {
    private fun sources() = AutonomousDiagnosticSources(core.value, root.value, config.value)

    private val mutable = MutableStateFlow(autonomousDiagnosticSnapshot(sources(), 0, clock()))
    val snapshot: StateFlow<AutonomousDiagnosticSnapshot> = mutable.asStateFlow()

    init {
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            combine(core, root, config, ::AutonomousDiagnosticSources).collect { sources ->
                if (sources != mutable.value.sources) {
                    mutable.value = autonomousDiagnosticSnapshot(sources, mutable.value.revision + 1, clock())
                }
            }
        }
    }

    suspend fun awaitSnapshot(requestedRoot: RootSnapshot? = null): AutonomousDiagnosticSnapshot =
        snapshot.first { candidate ->
            candidate === snapshot.value && candidate.sources == sources() &&
                (!candidate.sources.core.current || requestedRoot == null || candidate.includesRoot(requestedRoot))
        }
}
