package dev.okhsunrog.vpnhide

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import uniffi.vpnhide_core_ffi.CoreApplyState
import uniffi.vpnhide_core_ffi.CoreException
import uniffi.vpnhide_core_ffi.CoreObservationFreshness
import uniffi.vpnhide_core_ffi.CoreReconcileReply
import uniffi.vpnhide_core_ffi.CoreRemovalResult
import uniffi.vpnhide_core_ffi.CoreSaveReply

private data class ConfigIntentRequest(
    val id: Long,
    val mutation: CanonicalMutation,
    val completion: CompletableDeferred<CanonicalWriteResult>,
    var writes: Set<ConfigField> = mutation.writes,
    var conflicts: Set<ConfigField> = emptySet(),
)

private data class ConfigIntentOutcome(
    val completion: ConfigCompletion = ConfigCompletion.NoReply,
    val failure: TransitionFailure? = null,
    val nativeCapacity: NativeCapacityRefusal? = null,
    /** Only a core config operation can be queried; uncertain fixed effects are never replayed. */
    val uncertainOperation: Long? = null,
)

private sealed interface ConfigIntentMessage {
    data class Initialize(
        val completion: CompletableDeferred<ConfigCoordinatorMode>,
    ) : ConfigIntentMessage

    data class SaveReadback(
        val request: ConfigIntentRequest,
        val reply: CoreReply,
    ) : ConfigIntentMessage

    data class Initialized(
        val reply: CoreReply,
    ) : ConfigIntentMessage

    data class Publication(
        val update: CoreSessionUpdate,
    ) : ConfigIntentMessage

    data class Submit(
        val request: ConfigIntentRequest,
    ) : ConfigIntentMessage

    data class Draft(
        val id: Long,
        val fields: Set<ConfigField>,
    ) : ConfigIntentMessage

    data class Prepared(
        val request: ConfigIntentRequest,
        val reply: CoreReply,
    ) : ConfigIntentMessage

    data class Finished(
        val request: ConfigIntentRequest,
        val outcome: ConfigIntentOutcome,
        val recovery: Boolean = false,
    ) : ConfigIntentMessage

    data object Retry : ConfigIntentMessage
}

/**
 * Owns app intents, drafts and completion waiters. Core owns phase execution, admission and
 * recovery. Cancelling a waiter cannot cancel a request already admitted by Core.
 */
internal class ConfigCoordinator(
    private val prepareCore: () -> CoreSessionClient?,
    private val scope: CoroutineScope,
    private val confirmed: (CanonicalConfig) -> Unit = {},
    refresh: suspend () -> Unit = {},
    private val invalidateObservations: () -> Unit = {},
    private val newOperationId: () -> Long = CoreOperationIds::next,
) {
    private val messages = Channel<ConfigIntentMessage>(Channel.UNLIMITED)
    private val refreshRequests = Channel<Unit>(Channel.CONFLATED)
    private val mutableView = MutableStateFlow(ConfigCoordinatorView())
    val view = mutableView.asStateFlow()
    private val queue = ArrayDeque<ConfigIntentRequest>()
    private val drafts = mutableMapOf<Long, Set<ConfigField>>()
    private val initializers = mutableListOf<CompletableDeferred<ConfigCoordinatorMode>>()
    private var client: CoreSessionClient? = null
    private var publication = CoreSessionUpdate()
    private var active: ConfigIntentRequest? = null
    private var held: Pair<ConfigIntentRequest, Long?>? = null
    private var initializing = false

    init {
        scope.launch { for (message in messages) consume(message) }
        scope.launch {
            for (request in refreshRequests) {
                val _ = runCatching { refresh() }
            }
        }
    }

    suspend fun initialize(): ConfigCoordinatorMode {
        val result = CompletableDeferred<ConfigCoordinatorMode>()
        messages.send(ConfigIntentMessage.Initialize(result))
        return result.await()
    }

    suspend fun submit(mutation: CanonicalMutation): CanonicalWriteResult {
        val result = CompletableDeferred<CanonicalWriteResult>()
        messages.send(ConfigIntentMessage.Submit(ConfigIntentRequest(newOperationId(), mutation, result)))
        return result.await()
    }

    fun draftChanged(
        id: Long,
        fields: Set<ConfigField>,
    ) {
        messages.trySend(ConfigIntentMessage.Draft(id, configFieldSnapshot(fields)))
    }

    fun retry() {
        messages.trySend(ConfigIntentMessage.Retry)
    }

    private fun consume(message: ConfigIntentMessage) {
        when (message) {
            is ConfigIntentMessage.Initialize -> initialize(message.completion)
            is ConfigIntentMessage.Initialized -> initialized(message.reply)
            is ConfigIntentMessage.SaveReadback -> saveReadback(message)
            is ConfigIntentMessage.Publication -> acceptPublication(client?.updates?.value ?: message.update)
            is ConfigIntentMessage.Submit -> acceptIntent(message.request)
            is ConfigIntentMessage.Draft -> draft(message)
            is ConfigIntentMessage.Prepared -> prepared(message)
            is ConfigIntentMessage.Finished -> finished(message)
            ConfigIntentMessage.Retry -> retryReadback()
        }
    }

    private fun initialize(completion: CompletableDeferred<ConfigCoordinatorMode>) {
        if (client != null && publication.current) {
            completion.complete(view.value.mode)
            return
        }
        initializers.add(completion)
        if (initializing) return
        val session =
            client ?: prepareCore()?.also { attached ->
                client = attached
                scope.launch { attached.updates.collect { messages.send(ConfigIntentMessage.Publication(it)) } }
            }
        if (session == null) {
            initialized(CoreReply.Unreachable)
            return
        }
        initializing = true
        publish()
        scope.launch { messages.send(ConfigIntentMessage.Initialized(session.read())) }
    }

    private fun initialized(reply: CoreReply) {
        initializing = false
        updateFromReply(reply)
        publish()
        initializers.forEach { it.complete(view.value.mode) }
        initializers.clear()
        startNext()
    }

    private fun acceptPublication(update: CoreSessionUpdate) {
        val before = publication.state
        val wasCurrent = publication.current
        publication = update
        acceptCoreFacts(before, update, wasCurrent)
        publish()
        observeHeldOperation(update)
        startNext()
    }

    private fun acceptCoreFacts(
        before: CoreStateView?,
        update: CoreSessionUpdate,
        wasCurrent: Boolean,
    ) {
        val after = update.state
        if (update.current && after != null) {
            // Startup owns the first root snapshot and seeds its dependents. An
            // unsolicited initial refresh races that read for core's single root slot.
            if (before != null && (!wasCurrent || !before.sameRootInputs(after))) {
                invalidateObservations()
                refreshRequests.trySend(Unit)
            }
            (after.canonical as? RootCanonicalRead.Available)?.config?.let { confirmed(it) }
        } else if (before != null && view.value.mode != ConfigCoordinatorMode.Unavailable) {
            invalidateObservations()
        }
    }

    private fun observeHeldOperation(update: CoreSessionUpdate) {
        val pending = held ?: return
        val state = update.state ?: return
        val canRead = !state.mutationHeld || (pending.second == null && state.canSave)
        if (update.current && pending.second !in state.operationsInFlight && canRead) retryReadback()
    }

    private fun acceptIntent(request: ConfigIntentRequest) {
        publish()
        val failure =
            when {
                request.mutation.removesCanonical && (publication.state?.activeCaptures ?: 0) > 0 -> "capture_active"

                (held != null || publication.state?.let { it.mutationHeld && !it.canSave } == true) &&
                    !recoveryAllowed(publication.state?.recovery, request.mutation) -> "MutationPaused"

                !publication.current || initializing -> view.value.mode.name

                publication.state?.canonical !is RootCanonicalRead.Available && !request.mutation.bootstrap &&
                    !request.mutation.removesCanonical &&
                    !recoveryAllowed(
                        publication.state?.recovery,
                        request.mutation,
                    )
                -> view.value.mode.name

                else -> null
            }
        if (failure != null) {
            request.completion.complete(CanonicalWriteResult(-1, failure))
            return
        }
        queue.addLast(request)
        publish()
        startNext()
    }

    private fun startNext() {
        if (active != null || queue.isEmpty() || !publication.current) return
        if (held != null && !recoveryAllowed(publication.state?.recovery, queue.first().mutation)) return
        val session = client ?: return
        val request = queue.removeFirst()
        active = request
        publish()
        scope.launch { messages.send(ConfigIntentMessage.Prepared(request, session.read())) }
    }

    private fun prepared(message: ConfigIntentMessage.Prepared) {
        if (active != message.request) return
        updateFromReply(message.reply)
        val state = publication.state.takeIf { publication.current && message.reply is CoreReply.Observed }
        val request = message.request
        val preparation =
            state?.let {
                prepareConfigIntent(it.canonical, request.mutation)
            }
        if (preparation !is ConfigIntentPreparation.Prepared) {
            val failure = (preparation as? ConfigIntentPreparation.Failed)?.reason ?: TransitionFailure.ReadFailed
            finished(ConfigIntentMessage.Finished(request, ConfigIntentOutcome(failure = failure)))
            return
        }
        request.writes = preparation.intent.writes
        request.conflicts = conflicts(request)
        if (request.conflicts.isNotEmpty()) {
            finished(ConfigIntentMessage.Finished(request, ConfigIntentOutcome(failure = TransitionFailure.UiEditConflict)))
            return
        }
        scope.launch {
            val outcome =
                runCatching { executeIntent(request, requireNotNull(state), preparation.intent) }
                    .getOrElse { ConfigIntentOutcome(failure = TransitionFailure.ValidationFailed) }
            messages.send(ConfigIntentMessage.Finished(request, outcome))
        }
    }

    private suspend fun executeIntent(
        request: ConfigIntentRequest,
        state: CoreStateView,
        intent: PreparedConfigIntent,
    ): ConfigIntentOutcome {
        val session = requireNotNull(client)
        val command =
            try {
                when (val write = coreWrite(state.configRevision, request.mutation, intent)) {
                    CoreWrite.RemoveVpnHide -> {
                        val result = session.removeVpnHide(state)
                        return ConfigIntentOutcome(
                            ConfigCompletion.Removal(result),
                            if (result == CoreRemovalResult.PENDING_REBOOT) null else TransitionFailure.ExecutionFailed,
                        )
                    }

                    CoreWrite.Fields -> {
                        if (intent.edits.isEmpty()) return ConfigIntentOutcome(ConfigCompletion.Unchanged)
                        return directOutcome(session.save(state, intent.edits.map(::coreFieldEdit)))
                    }

                    is CoreWrite.Reconcile -> {
                        when (val reply = session.reconcile(state, write.action)) {
                            is CoreReconcileReply.Complete -> {
                                return directOutcome(reply.result)
                            }

                            is CoreReconcileReply.RecoveryRequired -> {
                                reply.command
                            }
                        }
                    }

                    is CoreWrite.Durable -> {
                        write.command
                    }
                }
            } catch (_: CoreException) {
                // A missing response cannot authorize a recovery command.
                return ConfigIntentOutcome(failure = TransitionFailure.ApplicationUnknown)
            }
        // Only specialized commands have durable identities.
        val operation =
            runCatching { session.allocateOperationId() }.getOrElse {
                return ConfigIntentOutcome(failure = TransitionFailure.ReadFailed)
            }
        val reply = runCatching { session.submit(operation, command) }.getOrDefault(CoreReply.Uncertain)
        return commandOutcome(operation, reply)
    }

    private fun directOutcome(reply: CoreSaveReply): ConfigIntentOutcome {
        val completion = ConfigCompletion.Direct(reply)
        return when (reply) {
            is CoreSaveReply.Saved -> {
                val delivery = listOfNotNull(reply.native, reply.ports?.ipv4, reply.ports?.ipv6)
                val failure =
                    when {
                        delivery.any { it is CoreApplyState.Failed } -> {
                            TransitionFailure.ApplicationFailed
                        }

                        delivery.any { it is CoreApplyState.Unavailable } -> {
                            TransitionFailure.ResourceUnavailable
                        }

                        delivery.any {
                            it is CoreApplyState.Uncertain || it is CoreApplyState.Unknown || it is CoreApplyState.Applying
                        } -> {
                            TransitionFailure.ContextUnknown
                        }

                        else -> {
                            null
                        }
                    }
                ConfigIntentOutcome(completion, failure)
            }

            is CoreSaveReply.Refused -> {
                refused(CoreReply.Refused(reply.reason)).copy(completion = completion)
            }

            CoreSaveReply.StorageUnavailable -> {
                ConfigIntentOutcome(completion, TransitionFailure.ExecutionFailed)
            }

            CoreSaveReply.PersistenceUncertain -> {
                ConfigIntentOutcome(completion, TransitionFailure.ApplicationUnknown)
            }
        }
    }

    private fun refused(reply: CoreReply.Refused) =
        ConfigIntentOutcome(
            failure =
                if (reply.reason is uniffi.vpnhide_core_ffi.CoreSubmitRefusal.Conflict) {
                    TransitionFailure.UiEditConflict
                } else {
                    TransitionFailure.ExecutionFailed
                },
            nativeCapacity = reply.nativeCapacity,
        )

    private suspend fun commandOutcome(
        op: Long,
        reply: CoreReply,
    ): ConfigIntentOutcome {
        if (reply ==
            CoreReply.Uncertain
        ) {
            return readbackOutcome(op, runCatching { requireNotNull(client).operation(op) }.getOrDefault(CoreReply.Uncertain))
        }
        val result = reply
        return when (result) {
            is CoreReply.Accepted -> {
                if (result.record?.settled != null) recordOutcome(op, result.record) else awaitAcceptedOperation(op)
            }

            is CoreReply.Observed -> {
                recordOutcome(op, result.record)
            }

            is CoreReply.Refused -> {
                refused(result)
            }

            CoreReply.Unreachable, CoreReply.ProtocolSkew -> {
                ConfigIntentOutcome(failure = TransitionFailure.ReadFailed)
            }

            CoreReply.Uncertain -> {
                ConfigIntentOutcome(failure = TransitionFailure.ApplicationUnknown, uncertainOperation = op)
            }
        }
    }

    /** Accepted is durable admission, not completion. Keep the action pending
     * while the process-owned session observes progress; never resubmit it. */
    private suspend fun awaitAcceptedOperation(op: Long): ConfigIntentOutcome {
        val session = requireNotNull(client)
        var update = session.updates.value
        while (true) {
            if (!update.current || update.state?.storageFault != null) {
                return ConfigIntentOutcome(failure = TransitionFailure.ApplicationUnknown, uncertainOperation = op)
            }
            if (op !in update.state?.operationsInFlight.orEmpty()) {
                val reply = runCatching { session.operation(op) }.getOrDefault(CoreReply.Uncertain)
                val record = (reply as? CoreReply.Observed)?.record
                if (record?.settled != null) return recordOutcome(op, record)
                if (reply !is CoreReply.Observed || record == null) return readbackOutcome(op, reply)
            }
            val sequence = update.sequence
            update = session.updates.first { !it.current || it.sequence > sequence }
        }
    }

    /** Only an actual receipt can resolve an already uncertain dispatch. */
    private fun readbackOutcome(
        op: Long,
        reply: CoreReply,
    ): ConfigIntentOutcome =
        when (reply) {
            is CoreReply.Observed -> recordOutcome(op, reply.record)
            is CoreReply.Accepted -> recordOutcome(op, reply.record)
            else -> ConfigIntentOutcome(failure = TransitionFailure.ApplicationUnknown, uncertainOperation = op)
        }

    private fun recordOutcome(
        op: Long,
        record: CoreOperationRecord?,
    ): ConfigIntentOutcome =
        if (record == null || record.settled == null) {
            ConfigIntentOutcome(
                record?.let {
                    ConfigCompletion.Command(it.phases)
                } ?: ConfigCompletion.NoReply,
                TransitionFailure.ApplicationUnknown,
                uncertainOperation = op,
            )
        } else {
            ConfigIntentOutcome(
                ConfigCompletion.Command(record.phases),
                coreRecordFailure(record),
                uncertainOperation =
                    op.takeIf {
                        record.settled ==
                            PhaseOutcome.Unknown
                    },
            )
        }

    private fun finished(message: ConfigIntentMessage.Finished) {
        val request = message.request
        if (message.recovery) {
            if (held?.first != request) return
            mutableView.value = view.value.copy(rechecking = false)
            if (message.outcome.failure == TransitionFailure.ApplicationUnknown) return
            held = null
        } else if (active != request) {
            return
        }
        request.conflicts = request.conflicts + conflicts(request)
        val result =
            ConfigOperationResult(
                request.id,
                message.outcome.completion,
                when {
                    message.outcome.failure == TransitionFailure.ApplicationUnknown -> TransitionFailure.ApplicationUnknown
                    request.conflicts.isNotEmpty() -> TransitionFailure.UiEditConflict
                    else -> message.outcome.failure
                },
                request.conflicts,
                conflicts(request).isNotEmpty(),
            )
        if (message.outcome.failure == TransitionFailure.ApplicationUnknown) {
            held = request to message.outcome.uncertainOperation
        }
        if (recoveryAllowed(publication.state?.recovery, request.mutation) && message.outcome.failure == null) held = null
        active = null
        // Startup checks auto-hide after the first dashboard read. Nothing
        // changed in Core when that comparison produced no field edits.
        if (message.outcome.completion != ConfigCompletion.Unchanged &&
            message.outcome.completion !is ConfigCompletion.Removal
        ) {
            invalidateObservations()
            refreshRequests.trySend(Unit)
        }
        mutableView.value =
            view.value.copy(
                lastResult = result,
                lastNativeCapacity = message.outcome.nativeCapacity,
                recoveredResult = result.takeIf { message.recovery } ?: view.value.recoveredResult,
            )
        deliverIntentResult(request, message, result)
        if (held != null) pauseQueuedIntents()
        publish()
        if (held != null) observeHeldOperation(publication)
        startNext()
    }

    private fun deliverIntentResult(
        request: ConfigIntentRequest,
        message: ConfigIntentMessage.Finished,
        result: ConfigOperationResult,
    ) {
        if (!message.recovery) {
            request.completion.complete(
                CanonicalWriteResult(
                    if (result.failure ==
                        null
                    ) {
                        0
                    } else {
                        -1
                    },
                    "",
                    result,
                    message.outcome.nativeCapacity,
                ),
            )
        }
    }

    private fun pauseQueuedIntents() {
        while (queue.isNotEmpty()) {
            val pending = queue.removeFirst()
            val paused = ConfigOperationResult(pending.id, ConfigCompletion.NoReply, TransitionFailure.MutationPaused)
            pending.completion.complete(CanonicalWriteResult(-1, "MutationPaused", paused))
        }
    }

    private fun saveReadback(message: ConfigIntentMessage.SaveReadback) {
        // A fresh view unlocks editing. It cannot prove the outcome of the lost request.
        if (message.reply is CoreReply.Observed && held?.first == message.request) held = null
        mutableView.value = view.value.copy(rechecking = false)
        publication = client?.updates?.value ?: publication
        publish()
        startNext()
    }

    private fun retryReadback() {
        val session = client ?: return
        if (view.value.rechecking) return
        mutableView.value = view.value.copy(rechecking = true)
        val pending = held
        scope.launch {
            if (pending != null && pending.second == null) {
                messages.send(ConfigIntentMessage.SaveReadback(pending.first, session.readSettled()))
                return@launch
            }
            val reply = session.read()
            messages.send(ConfigIntentMessage.Initialized(reply))
            if (pending != null) {
                val outcome =
                    pending.second?.let { readbackOutcome(it, session.operation(it)) }
                        ?: ConfigIntentOutcome(failure = TransitionFailure.ApplicationUnknown)
                messages.send(ConfigIntentMessage.Finished(pending.first, outcome, recovery = true))
            } else {
                messages.send(ConfigIntentMessage.Publication(session.updates.value))
            }
        }
    }

    private fun draft(message: ConfigIntentMessage.Draft) {
        if (message.fields.isEmpty()) drafts.remove(message.id) else drafts[message.id] = message.fields
        active?.let { it.conflicts = it.conflicts + conflicts(it) }
    }

    private fun conflicts(request: ConfigIntentRequest): Set<ConfigField> =
        if (request.mutation.protectsDrafts || request.mutation.source == OperationSource.Bridge) {
            conflictingFields(request.writes, drafts.values.flatten().toSet())
        } else {
            emptySet()
        }

    private fun updateFromReply(
        @Suppress("UNUSED_PARAMETER") reply: CoreReply,
    ) {
        client?.updates?.value?.let(::acceptPublication)
    }

    private fun publish() {
        val state = publication.state
        val mode =
            when {
                initializing -> ConfigCoordinatorMode.Initializing
                held != null || (state?.mutationHeld == true && !state.canSave) -> ConfigCoordinatorMode.Paused
                !publication.current -> ConfigCoordinatorMode.Unavailable
                state?.canonical == RootCanonicalRead.Missing -> ConfigCoordinatorMode.Missing
                state?.canonical == RootCanonicalRead.Invalid -> ConfigCoordinatorMode.Invalid
                state?.canonical is RootCanonicalRead.Available -> ConfigCoordinatorMode.Open
                else -> ConfigCoordinatorMode.Unavailable
            }
        val requests = listOfNotNull(active) + queue
        mutableView.value =
            view.value.copy(
                mode = mode,
                confirmed = (state?.canonical as? RootCanonicalRead.Available)?.config,
                coreCurrent = publication.current,
                coreEpoch = state?.epoch,
                coreSequence = publication.sequence,
                operations = requests.mapTo(linkedSetOf()) { it.id },
                pending = pendingConfigToggles(requests.map { it.mutation }),
                activeCaptures = state?.activeCaptures ?: 0,
                desiredRevision = state?.configRevision,
                nativeObservationCurrent = publication.current && state?.nativeStatus?.observation == CoreObservationFreshness.CURRENT,
                coreOperations = state?.operationsInFlight.orEmpty().toSet(),
                heldResources = state?.heldResources.orEmpty(),
                recovery = state?.recovery.takeIf { publication.current },
                startupError = state?.startupError,
                storageFault = state?.storageFault,
                canRepair = publication.current && state?.recovery?.let { it.repair == null } == true,
                rechecking = view.value.rechecking && (held != null || initializing),
            )
    }
}
