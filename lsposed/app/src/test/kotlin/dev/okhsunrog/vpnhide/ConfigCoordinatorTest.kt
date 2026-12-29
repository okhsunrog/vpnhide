package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.core.CoreRootEffect
import dev.okhsunrog.vpnhide.picker.AppAutoHideSignal
import dev.okhsunrog.vpnhide.picker.AutoHideScan
import dev.okhsunrog.vpnhide.picker.applyAutoHiddenPackages
import dev.okhsunrog.vpnhide.settings.removalMutation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreApplyState
import uniffi.vpnhide_core_ffi.CoreCommand
import uniffi.vpnhide_core_ffi.CoreException
import uniffi.vpnhide_core_ffi.CoreFieldEdit
import uniffi.vpnhide_core_ffi.CoreReconcileAction
import uniffi.vpnhide_core_ffi.CoreReconcileReply
import uniffi.vpnhide_core_ffi.CoreRemovalResult
import uniffi.vpnhide_core_ffi.CoreRestartScope
import uniffi.vpnhide_core_ffi.CoreSaveReply

@OptIn(ExperimentalCoroutinesApi::class)
class ConfigCoordinatorTest {
    @Test
    fun `unchanged startup auto hide keeps the dashboard observation but a new match refreshes it`() =
        runTest {
            val self = "dev.okhsunrog.vpnhide"
            val first = AutoHideScan(listOf(AppAutoHideSignal("app.one", declaresVpnService = true)), partial = false)
            val saved = applyAutoHiddenPackages(CanonicalConfig(), self, first)
            val core = FakeSession().apply { publish(saved) }
            var invalidations = 0
            var refreshes = 0
            val owner =
                ConfigCoordinator(
                    { core },
                    backgroundScope,
                    refresh = { refreshes++ },
                    invalidateObservations = { invalidations++ },
                )
            val init = async { owner.initialize() }
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Open, init.await())

            fun scan(input: AutoHideScan) =
                async {
                    owner.submit(
                        CanonicalMutation(emptyList(), source = OperationSource.System) { applyAutoHiddenPackages(it, self, input) },
                    )
                }
            val unchanged = scan(first)
            runCurrent()
            assertEquals(0, core.submitCount)
            assertTrue(unchanged.await().succeeded)
            assertEquals(0, invalidations)
            assertEquals(0, refreshes)

            val next = first.copy(signals = first.signals + AppAutoHideSignal("app.two", declaresVpnService = true))
            val changed = scan(next)
            runCurrent()
            assertEquals(1, core.submitCount)
            core.complete(core.saves.receive(), applyAutoHiddenPackages(saved, self, next))
            runCurrent()
            assertTrue(changed.await().succeeded)
            assertTrue(invalidations > 0 && refreshes > 0)
            assertTrue(requireNotNull(owner.view.value.confirmed).apps.getValue("app.two").hidden)
        }

    @Test
    fun `same state reconnect refreshes a root read that failed while offline`() =
        runTest {
            val core = FakeSession()
            var invalidations = 0
            var refreshes = 0
            val owner =
                ConfigCoordinator(
                    { core },
                    backgroundScope,
                    refresh = { refreshes++ },
                    invalidateObservations = { invalidations++ },
                )
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val accepted = core.updates.value
            core.updates.value = accepted.copy(current = false, sequence = 1)
            runCurrent()
            assertEquals(1, invalidations)
            core.updates.value = accepted.copy(current = true, sequence = 2)
            runCurrent()
            assertEquals(2, invalidations)
            assertEquals(1, refreshes)
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
        }

    @Test
    fun `initial publication leaves the first root read to startup and later changes refresh it`() =
        runTest {
            val core = FakeSession()
            var invalidations = 0
            var refreshes = 0
            val owner =
                ConfigCoordinator(
                    { core },
                    backgroundScope,
                    refresh = { refreshes++ },
                    invalidateObservations = { invalidations++ },
                )
            val init = async { owner.initialize() }
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Open, init.await())
            assertEquals(0, invalidations)
            assertEquals(0, refreshes)

            core.publish(CanonicalConfig(debugSwitch = true))
            runCurrent()
            assertEquals(1, invalidations)
            assertEquals(1, refreshes)
            assertTrue(requireNotNull(owner.view.value.confirmed).debugSwitch)
        }

    @Test
    fun `ordinary batch returns directly without a durable ID or lookup`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Open, init.await())
            val saving = async { owner.submit(CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)))) }
            runCurrent()
            val request = core.saves.receive()
            assertEquals(0, core.allocations)
            val edit = request.edits.single() as CoreFieldEdit.Toggle
            assertTrue(edit.enabled)
            core.complete(request, CanonicalConfig(debugSwitch = true))
            runCurrent()
            assertTrue(saving.await().succeeded)
            assertTrue(requireNotNull(owner.view.value.confirmed).debugSwitch)
            assertTrue(
                owner.view.value.operations
                    .isEmpty(),
            )
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `independent save remains available during a Native maintenance hold`() =
        runTest {
            val core = FakeSession()
            core.updates.value = CoreSessionUpdate(core.state.copy(mutationHeld = true, canSave = true), current = true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            assertEquals(ConfigCoordinatorMode.Open, owner.initialize())
            val saving = async { owner.submit(CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.AutoHideName, true)))) }
            val request = core.saves.receive()
            core.complete(request, CanonicalConfig())
            assertTrue(saving.await().succeeded)
            assertEquals(0, core.allocations)
            assertTrue(core.queries.tryReceive().isFailure)
        }

    @Test
    fun `cancelling a screen waiter does not cancel its accepted operation`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)))) }
            runCurrent()
            val request = core.saves.receive()
            saving.cancel()
            core.complete(request, CanonicalConfig(debugSwitch = true))
            runCurrent()
            assertTrue(requireNotNull(owner.view.value.confirmed).debugSwitch)
            assertTrue(
                owner.view.value.operations
                    .isEmpty(),
            )
        }

    @Test
    fun `core logcat lease publications update app logging without a config action`() =
        runTest {
            val core = FakeSession()
            var appDebug = false
            val owner = ConfigCoordinator({ core }, backgroundScope, confirmed = { appDebug = it.debug })
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            core.publish(CanonicalConfig(debug = true), debugLease = true)
            runCurrent()
            assertTrue(appDebug)
            assertTrue(requireNotNull(owner.view.value.confirmed).debug)
            core.publish(CanonicalConfig(), debugLease = false)
            runCurrent()
            assertFalse(appDebug)
            assertEquals(0, core.submitCount)
        }

    @Test
    fun `same value bridge intent respects drafts before dispatch`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            owner.draftChanged(5, setOf(ConfigField(listOf("debugSwitch"))))
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving =
                async {
                    owner.submit(
                        CanonicalMutation(
                            listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, false)),
                            source = OperationSource.Bridge,
                        ),
                    )
                }
            runCurrent()
            assertEquals(TransitionFailure.UiEditConflict, saving.await().operation?.failure)
            assertEquals(0, core.submitCount)
        }

    @Test
    fun `late draft conflict retains actual persistence evidence`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving =
                async {
                    owner.submit(
                        CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)), source = OperationSource.Bridge),
                    )
                }
            runCurrent()
            val request = core.saves.receive()
            owner.draftChanged(5, setOf(ConfigField(listOf("debugSwitch"))))
            runCurrent()
            core.complete(request, CanonicalConfig(debugSwitch = true))
            runCurrent()
            val result = requireNotNull(saving.await().operation)
            assertEquals(TransitionFailure.UiEditConflict, result.failure)
            assertTrue(result.settingsChanged)
            assertTrue(result.phases.isEmpty())
            assertTrue(result.draftPending)
        }

    @Test
    fun `lost save waits for the writer and never invents a historical result`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving =
                async {
                    owner.submit(
                        CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)), source = OperationSource.Bridge),
                    )
                }
            runCurrent()
            val request = core.saves.receive()
            owner.draftChanged(5, setOf(ConfigField(listOf("debugSwitch"))))
            runCurrent()
            request.reply.complete(CoreSaveReply.PersistenceUncertain)
            runCurrent()
            val unresolved = requireNotNull(saving.await().operation)
            assertEquals(TransitionFailure.ApplicationUnknown, unresolved.failure)
            assertEquals(ConfigCompletion.Direct(CoreSaveReply.PersistenceUncertain), unresolved.completion)
            assertTrue(unresolved.phases.isEmpty())
            assertTrue(unresolved.conflicts.isNotEmpty())
            assertEquals(ConfigCoordinatorMode.Paused, owner.view.value.mode)
            core.publish(CanonicalConfig(debugSwitch = true))
            core.barrier.complete(CoreReply.Observed(core.state))
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
            assertEquals(null, owner.view.value.recoveredResult)
            assertTrue(requireNotNull(owner.view.value.confirmed).debugSwitch)
            assertEquals(0, core.allocations)
            assertTrue(core.queries.tryReceive().isFailure)
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `uncertain secret command is recovered by its durable id without replay`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(emptyList(), coupledEffects = listOf(CoreRootEffect.ClearSuperkey))) }
            runCurrent()
            val request = core.submissions.receive()
            assertEquals(CoreCommand.ClearSuperkey(0u), request.command)
            request.reply.complete(CoreReply.Uncertain)
            runCurrent()
            val query = core.queries.receive()
            assertEquals(request.op, query.op)
            query.reply.complete(CoreReply.Observed(core.state))
            runCurrent()
            assertEquals(TransitionFailure.ApplicationUnknown, saving.await().operation?.failure)
            owner.retry()
            runCurrent()
            core.queries
                .receive()
                .reply
                .complete(CoreReply.Observed(core.state, receipt(request.op)))
            runCurrent()
            assertEquals(1, core.submitCount)
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
        }

    @Test
    fun `uncertain backend choice is recovered by its durable id without replay`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val choice =
                uniffi.vpnhide_core_ffi.CoreBackendChoiceRequest(
                    0u,
                    uniffi.vpnhide_core_ffi.CoreBackendPreference.KMOD,
                    null,
                )
            val saving =
                async {
                    owner.submit(
                        CanonicalMutation(
                            emptyList(),
                            coupledEffects = listOf(CoreRootEffect.StageBackendChoice(choice)),
                            protectAllDrafts = true,
                        ),
                    )
                }
            runCurrent()
            val request = core.submissions.receive()
            assertEquals(CoreCommand.StageBackendChoice(0u, choice), request.command)
            request.reply.complete(CoreReply.Uncertain)
            runCurrent()
            val query = core.queries.receive()
            assertEquals(request.op, query.op)
            query.reply.complete(CoreReply.Observed(core.state))
            runCurrent()
            assertEquals(TransitionFailure.ApplicationUnknown, saving.await().operation?.failure)
            owner.retry()
            runCurrent()
            core.queries
                .receive()
                .reply
                .complete(
                    CoreReply.Observed(
                        core.state,
                        CoreOperationRecord(
                            request.op,
                            mapOf(ConfigPhase.Maintenance to PhaseOutcome.Confirmed),
                            PhaseOutcome.Confirmed,
                        ),
                    ),
                )
            runCurrent()
            assertEquals(1, core.submitCount)
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
        }

    @Test
    fun `disconnect retains last good values but prevents new writes`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            core.updates.value = core.updates.value.copy(current = false)
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Unavailable, owner.view.value.mode)
            assertEquals(CanonicalConfig(), owner.view.value.confirmed)
            val saving = async { owner.submit(CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)))) }
            runCurrent()
            assertFalse(saving.await().succeeded)
            assertEquals(0, core.submitCount)
        }

    @Test
    fun `failed receipt queries keep uncertain admission paused`() =
        runTest {
            val core = FakeSession(recoveryRequired = true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val request = core.submissions.receive()
            request.reply.complete(CoreReply.Uncertain)
            runCurrent()
            core.queries
                .receive()
                .reply
                .complete(CoreReply.Unreachable)
            runCurrent()
            assertEquals(TransitionFailure.ApplicationUnknown, saving.await().operation?.failure)
            owner.retry()
            runCurrent()
            core.queries
                .receive()
                .reply
                .complete(CoreReply.ProtocolSkew)
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Paused, owner.view.value.mode)
            val refused = async { owner.submit(CanonicalMutation(listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, false)))) }
            runCurrent()
            assertFalse(refused.await().succeeded)
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `saving a key is one durable command and displays core phase evidence`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving =
                async {
                    owner.submit(
                        CanonicalMutation(
                            listOf(CanonicalEdit.Toggle(CanonicalToggle.RememberSuperkey, true)),
                            coupledEffects = listOf(CoreRootEffect.SetSuperkey("private")),
                        ),
                    )
                }
            runCurrent()
            val request = core.submissions.receive()
            val command = request.command as CoreCommand.SetSuperkey
            assertTrue(command.remember)
            core.publish(CanonicalConfig(settings = CanonicalSettings(rememberSuperkey = true)))
            val record =
                CoreOperationRecord(
                    request.op,
                    mapOf(
                        ConfigPhase.Persist to PhaseOutcome.Confirmed,
                        ConfigPhase.Secret to PhaseOutcome.Confirmed,
                        ConfigPhase.Native to PhaseOutcome.FailedKnown,
                    ),
                    PhaseOutcome.FailedKnown,
                )
            request.reply.complete(CoreReply.Accepted(request.op, record, core.state))
            runCurrent()
            val result = saving.await()
            assertFalse(result.succeeded)
            assertEquals(PhaseOutcome.Confirmed, result.operation?.phases?.get(ConfigPhase.Secret))
            assertEquals(PhaseOutcome.Confirmed, result.operation?.phases?.get(ConfigPhase.Persist))
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `accepted running receipt is queried even when its publication already reports no operation`() =
        runTest {
            val core = FakeSession(recoveryRequired = true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val command = core.submissions.receive()
            command.reply.complete(CoreReply.Accepted(command.op, null, core.state))
            runCurrent()
            assertFalse(saving.isCompleted)
            val query = core.queries.receive()
            assertEquals(command.op, query.op)
            query.reply.complete(CoreReply.Observed(core.state, receipt(command.op)))
            runCurrent()
            assertTrue(saving.await().succeeded)
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `ordinary repair carries restart scope without a persist result or operation ID`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val policy = CoreApplyState.RestartRequired(CoreRestartScope.DEVICE)
            core.directReply.complete(CoreReconcileReply.Complete(CoreSaveReply.Saved(0uL, false, policy, null)))
            val repair = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val result = requireNotNull(repair.await().operation)
            assertEquals(listOf(CoreReconcileAction.REPAIR), core.actions)
            assertEquals(policy, result.save?.native)
            assertFalse(result.settingsChanged)
            assertTrue(result.phases.isEmpty())
            assertEquals(null, result.failure)
            assertEquals(0, core.allocations)
            assertTrue(core.submissions.tryReceive().isFailure)
            assertTrue(core.queries.tryReceive().isFailure)
        }

    @Test
    fun `lost repair response waits for current state and never dispatches recovery`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            core.directReply.completeExceptionally(CoreException.Transport(2uL, "lost"))
            val repair = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            assertEquals(TransitionFailure.ApplicationUnknown, repair.await().operation?.failure)
            assertEquals(ConfigCoordinatorMode.Paused, owner.view.value.mode)
            core.barrier.complete(CoreReply.Observed(core.state))
            runCurrent()
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
            assertEquals(listOf(CoreReconcileAction.REPAIR), core.actions)
            assertEquals(0, core.allocations)
            assertTrue(core.submissions.tryReceive().isFailure)
            assertTrue(core.queries.tryReceive().isFailure)
        }

    @Test
    fun `explicit repair is available after restart for core held native delivery`() =
        runTest {
            val core = FakeSession(recoveryRequired = true)
            core.updates.value =
                CoreSessionUpdate(
                    core.state.copy(
                        mutationHeld = true,
                        heldResources = setOf(ConfigPhase.Native),
                        recovery = uniffi.vpnhide_core_ffi.CoreRecoveryAccess(null, null, null, null, null),
                    ),
                    true,
                )
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            assertEquals(ConfigCoordinatorMode.Paused, owner.view.value.mode)
            assertTrue(owner.view.value.canRepair)
            val repair = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val command = core.submissions.receive()
            assertEquals(CoreCommand.RecoverActivation(0u), command.command)
            core.updates.value = CoreSessionUpdate(core.state.copy(mutationHeld = false, heldResources = emptySet()), true)
            command.reply.complete(CoreReply.Accepted(command.op, receipt(command.op), core.state))
            runCurrent()
            assertTrue(repair.await().succeeded)
            assertEquals(ConfigCoordinatorMode.Open, owner.view.value.mode)
        }

    @Test
    fun `accepted pending operation stays active until publication and receipt settle`() =
        runTest {
            val core = FakeSession(recoveryRequired = true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val request = core.submissions.receive()
            core.updates.value = CoreSessionUpdate(core.state.copy(operationsInFlight = listOf(request.op)), true, sequence = 1)
            request.reply.complete(CoreReply.Accepted(request.op, receipt(request.op).copy(settled = null), core.state))
            runCurrent()
            assertFalse(saving.isCompleted)
            assertTrue(
                owner.view.value.operations
                    .isNotEmpty(),
            )
            assertEquals(null, owner.view.value.lastResult)
            core.updates.value = CoreSessionUpdate(core.state.copy(operationsInFlight = emptyList()), true, sequence = 2)
            runCurrent()
            val query = core.queries.receive()
            assertEquals(request.op, query.op)
            query.reply.complete(CoreReply.Observed(core.state, receipt(request.op)))
            runCurrent()
            assertTrue(saving.await().succeeded)
            assertEquals(1, core.submitCount)
        }

    @Test
    fun `storage fault after admission pauses without inventing a terminal receipt`() =
        runTest {
            val core = FakeSession(recoveryRequired = true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val saving = async { owner.submit(CanonicalMutation(emptyList(), forceActivation = true)) }
            runCurrent()
            val request = core.submissions.receive()
            core.updates.value = CoreSessionUpdate(core.state.copy(operationsInFlight = listOf(request.op)), true, sequence = 1)
            request.reply.complete(CoreReply.Accepted(request.op, receipt(request.op).copy(settled = null), core.state))
            runCurrent()
            core.updates.value = CoreSessionUpdate(core.state.copy(storageFault = "disk failed", mutationHeld = true), true, sequence = 2)
            runCurrent()
            assertEquals(TransitionFailure.ApplicationUnknown, saving.await().operation?.failure)
            assertEquals("disk failed", owner.view.value.storageFault)
            assertEquals(1, core.submitCount)
        }

    private companion object {
        fun receipt(op: Long) =
            CoreOperationRecord(
                op,
                mapOf(
                    ConfigPhase.Persist to PhaseOutcome.Confirmed,
                    ConfigPhase.Native to PhaseOutcome.Confirmed,
                ),
                PhaseOutcome.Confirmed,
            )
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class RemovalCoordinatorTest {
    @Test
    fun `removal respects drafts and returns only the explicit terminal result`() =
        runTest {
            val core = FakeSession()
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            owner.draftChanged(2, setOf(ConfigField(listOf("apps", "app.one"))))
            val blocked = owner.submit(removalMutation())
            assertEquals(TransitionFailure.UiEditConflict, blocked.operation?.failure)
            assertTrue(core.removals.isEmpty())
            owner.draftChanged(2, emptySet())
            core.removalReply = CoreRemovalResult.PENDING_UPDATE
            val deferred = owner.submit(removalMutation())
            assertFalse(deferred.succeeded)
            assertEquals(ConfigCompletion.Removal(CoreRemovalResult.PENDING_UPDATE), deferred.operation?.completion)
            core.removalReply = CoreRemovalResult.PENDING_REBOOT
            val result = owner.submit(removalMutation())
            assertTrue(result.succeeded)
            assertEquals(ConfigCompletion.Removal(CoreRemovalResult.PENDING_REBOOT), result.operation?.completion)
            assertEquals(listOf(core.state, core.state), core.removals)
            assertEquals(0, core.allocations)
            assertEquals(0, core.submitCount)
        }

    @Test
    fun `published capture ownership blocks full reset before dispatch`() =
        runTest {
            val core = FakeSession()
            core.updates.value = CoreSessionUpdate(core.state.copy(activeCaptures = 1), true)
            val owner = ConfigCoordinator({ core }, backgroundScope)
            val init = async { owner.initialize() }
            runCurrent()
            init.await()
            val reset =
                async {
                    owner.submit(
                        CanonicalMutation(
                            emptyList(),
                            removesCanonical = true,
                            coupledEffects = listOf(CoreRootEffect.RemoveVpnHide),
                        ),
                    )
                }
            runCurrent()
            assertEquals("capture_active", reset.await().output)
            assertEquals(0, core.submitCount)
        }
}

private class FakeSession(
    private val recoveryRequired: Boolean = false,
) : CoreSessionClient {
    val actions = mutableListOf<CoreReconcileAction>()
    val directReply = CompletableDeferred<CoreReconcileReply>()
    val removals = mutableListOf<CoreStateView>()
    var removalReply = CoreRemovalResult.PENDING_REBOOT

    override suspend fun removeVpnHide(state: CoreStateView): CoreRemovalResult {
        removals += state
        return removalReply
    }

    override suspend fun reconcile(
        state: CoreStateView,
        action: CoreReconcileAction,
    ): CoreReconcileReply {
        actions += action
        if (recoveryRequired) {
            check(action == CoreReconcileAction.REPAIR)
            return CoreReconcileReply.RecoveryRequired(CoreCommand.RecoverActivation(state.configRevision.toULong()))
        }
        return directReply.await()
    }

    override val updates =
        MutableStateFlow(
            CoreSessionUpdate(CoreStateView(1, 0, RootCanonicalRead.Available(CanonicalConfig()), emptyList()), current = true),
        )
    val state: CoreStateView get() = requireNotNull(updates.value.state)
    val saves = Channel<Save>(Channel.UNLIMITED)
    val submissions = Channel<Submission>(Channel.UNLIMITED)
    val queries = Channel<Query>(Channel.UNLIMITED)
    var submitCount = 0

    override suspend fun read(): CoreReply = CoreReply.Observed(state)

    override suspend fun requestDiagnosticRun(force: Boolean): uniffi.vpnhide_core_ffi.CoreDiagnosticRun =
        error("config coordination must not request a suite")

    private var next = 1000L

    val barrier = CompletableDeferred<CoreReply>()
    val allocations: Int get() = (next - 1000).toInt()

    override suspend fun readSettled(): CoreReply = barrier.await()

    override suspend fun save(
        state: CoreStateView,
        edits: List<CoreFieldEdit>,
    ): CoreSaveReply {
        submitCount++
        val request = Save(edits)
        saves.send(request)
        return request.reply.await()
    }

    override suspend fun allocateOperationId(): Long = ++next

    override suspend fun submit(
        op: Long,
        command: CoreCommand,
    ): CoreReply {
        submitCount++
        return Submission(op, command).let {
            submissions.send(it)
            it.reply.await()
        }
    }

    override suspend fun operation(op: Long): CoreReply =
        Query(op).let {
            queries.send(it)
            it.reply.await()
        }

    fun publish(
        config: CanonicalConfig,
        debugLease: Boolean = false,
    ) {
        updates.value =
            CoreSessionUpdate(
                state.copy(
                    configRevision = state.configRevision + 1,
                    revision = state.revision + 1,
                    canonical = RootCanonicalRead.Available(config),
                    debugLease = debugLease,
                ),
                current = true,
            )
    }

    fun complete(
        request: Save,
        config: CanonicalConfig,
    ) {
        publish(config)
        request.reply.complete(CoreSaveReply.Saved(state.configRevision.toULong(), true, null, null))
    }
}

private data class Save(
    val edits: List<CoreFieldEdit>,
    val reply: CompletableDeferred<CoreSaveReply> = CompletableDeferred(),
)

private data class Submission(
    val op: Long,
    val command: CoreCommand,
    val reply: CompletableDeferred<CoreReply> = CompletableDeferred(),
)

private data class Query(
    val op: Long,
    val reply: CompletableDeferred<CoreReply> = CompletableDeferred(),
)
