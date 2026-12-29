package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.core.CoreRootEffect
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreCommand
import uniffi.vpnhide_core_ffi.CoreReconcileAction

class CoreWriteTest {
    @Test
    fun `startup requests Core preparation without supplying a canonical replacement`() {
        val mutation =
            CanonicalMutation(
                emptyList(),
                bootstrap = true,
                protectAllDrafts = true,
                coupledEffects = listOf(CoreRootEffect.PrepareSelfTargets),
            )
        val prepared = prepareConfigIntent(RootCanonicalRead.Missing, mutation) as ConfigIntentPreparation.Prepared
        assertEquals(CoreWrite.Reconcile(CoreReconcileAction.PREPARE_SELF_TARGETS), coreWrite(0, mutation, prepared.intent))
        assertEquals(setOf("apps", "settings", "debug", "debugSwitch"), mutation.writes.map { it.segments.single() }.toSet())
    }

    @Test
    fun `legacy import and cleanup remain one durable command`() {
        val config = CanonicalConfig(apps = mapOf("app" to CanonicalApp(java = true)))
        val mutation = CanonicalMutation(listOf(CanonicalEdit.Replace(config)), coupledEffects = listOf(CoreRootEffect.DeleteLegacyConfig))
        val prepared = prepareConfigIntent(RootCanonicalRead.Available(CanonicalConfig()), mutation) as ConfigIntentPreparation.Prepared
        assertEquals(CoreWrite.Durable(CoreCommand.Import(7u, config.toCore(), true)), coreWrite(7, mutation, prepared.intent))
    }

    @Test
    fun `reset replaces all user rules from the fresh revision and keeps service settings`() {
        val before =
            CanonicalConfig(
                debug = true,
                debugSwitch = true,
                apps = mapOf("absent" to CanonicalApp(ports = true, hidden = true)),
                settings =
                    CanonicalSettings(
                        rememberSuperkey = true,
                        optionalFeatures = setOf(OPTIONAL_FEATURE_FILESYSTEM_IFACE_PATHS),
                        autoHideVpnServices = false,
                        autoHideVpnName = true,
                        autoHideExcludedPackages = setOf("excluded"),
                        autoHiddenPackages = setOf("absent"),
                    ),
            )
        val mutation = CanonicalMutation(emptyList(), protectAllDrafts = true, coupledEffects = listOf(CoreRootEffect.ResetRules))
        val prepared = prepareConfigIntent(RootCanonicalRead.Available(before), mutation) as ConfigIntentPreparation.Prepared
        val expected =
            canonicalConfigWithSelfTarget(
                CanonicalConfig(debug = true, debugSwitch = true, settings = CanonicalSettings(rememberSuperkey = true)),
                "dev.okhsunrog.vpnhide",
            )
        assertEquals(CoreWrite.Durable(CoreCommand.Import(8u, expected.toCore(), false)), coreWrite(8, mutation, prepared.intent))
        assertEquals(setOf("apps", "settings", "debug", "debugSwitch"), mutation.writes.map { it.segments.single() }.toSet())
    }

    @Test(expected = IllegalArgumentException::class)
    fun `secret command cannot silently discard unrelated config intent`() {
        val mutation =
            CanonicalMutation(
                listOf(CanonicalEdit.Toggle(CanonicalToggle.DebugSwitch, true)),
                coupledEffects = listOf(CoreRootEffect.SetSuperkey("private")),
            )
        val prepared = prepareConfigIntent(RootCanonicalRead.Available(CanonicalConfig()), mutation) as ConfigIntentPreparation.Prepared
        coreWrite(7, mutation, prepared.intent)
    }

    @Test
    fun `backend choice uses one durable command without canonical edits`() {
        val choice =
            uniffi.vpnhide_core_ffi.CoreBackendChoiceRequest(
                3u,
                uniffi.vpnhide_core_ffi.CoreBackendPreference.KMOD,
                null,
            )
        val mutation =
            CanonicalMutation(emptyList(), coupledEffects = listOf(CoreRootEffect.StageBackendChoice(choice)), protectAllDrafts = true)
        val config = CanonicalConfig(apps = mapOf("app" to CanonicalApp(java = true)))
        val prepared = prepareConfigIntent(RootCanonicalRead.Available(config), mutation) as ConfigIntentPreparation.Prepared
        assertEquals(config, prepared.intent.candidate)
        assertEquals(emptyList<CanonicalEdit>(), prepared.intent.edits)
        assertEquals(CoreWrite.Durable(CoreCommand.StageBackendChoice(7u, choice)), coreWrite(7, mutation, prepared.intent))
    }
}
