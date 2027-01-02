package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.settings.forgetAppSettings
import dev.okhsunrog.vpnhide.settings.unavailableConfiguredApps
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreExistingApps
import uniffi.vpnhide_core_ffi.CoreFieldEdit
import uniffi.vpnhide_core_ffi.parseCanonicalImport

class AutomaticAppsTest {
    private val self = "dev.okhsunrog.vpnhide"
    private val bank = "ru.example.bank"
    private val roles = AutomaticRole.entries.toSet()

    private fun prepared(
        base: CanonicalConfig,
        mutation: CanonicalMutation,
    ): PreparedConfigIntent = (prepareConfigIntent(RootCanonicalRead.Available(base), mutation) as ConfigIntentPreparation.Prepared).intent

    @Test
    fun `the scope picked in Settings reaches Core even though the canonical preview has no inventory`() {
        val base = CanonicalConfig()
        for (scope in CoreExistingApps.entries) {
            val edit = CanonicalEdit.RussianApps(roles, scope)
            val intent = prepared(base, CanonicalMutation(listOf(edit), protectAllDrafts = true))
            assertEquals(roles, intent.candidate.settings.russianApps.roles)
            assertTrue(intent.candidate.apps.isEmpty())
            assertEquals(edit, intent.edits.single())
            val ffi = coreFieldEdit(intent.edits.single()) as CoreFieldEdit.RussianApps
            assertEquals(scope, ffi.existing)
            assertEquals(edit, ffi.toCanonicalEdit())
        }
    }

    @Test
    fun `manual uncheck survives the editor and backup while the hook reads the resulting roles`() {
        val before =
            canonicalConfigWithSelfTarget(
                CanonicalConfig(
                    apps = mapOf(bank to CanonicalApp(java = true, native = NativeRole.All, hidden = true)),
                    settings = CanonicalSettings(russianApps = RussianAppRule(roles)),
                ),
                self,
            )
        val off = before.apps.getValue(bank).copy(native = NativeRole.Disabled)
        val change = CanonicalEdit.App(bank, CanonicalAppField.Native, off)
        val intent = prepared(before, CanonicalMutation(listOf(change)))
        val after = intent.edits.fold(before, ::applyCanonicalEdit)
        assertEquals(intent.candidate, after)
        assertEquals(
            setOf(AutomaticRole.Native),
            after.settings.russianApps.excluded
                .getValue(bank),
        )
        assertEquals(off, after.apps.getValue(bank))
        val encoded = canonicalConfigJson(after)
        assertEquals(after, parseCanonicalImport(encoded, self)?.toCanonical())
        assertEquals(after.apps, parseCanonicalConfig(encoded)?.apps)
        assertEquals(after, after.toCore().toCanonical())
        assertEquals(after, canonicalConfigSnapshot(after))
        val restore = change.copy(value = before.apps.getValue(bank))
        assertEquals(before, applyCanonicalEdit(after, restore))
    }

    @Test
    fun `an exception alone appears under unavailable apps and can be forgotten without deleting another role`() {
        val visible = "ru.visible"
        val rule = RussianAppRule(roles, mapOf(bank to setOf(AutomaticRole.AppHiding), visible to roles))
        val base = CanonicalConfig(settings = CanonicalSettings(russianApps = rule))
        val row = unavailableConfiguredApps(base, setOf(visible), self).single()
        assertEquals(bank, row.packageName)
        assertTrue(row.roles.isEmpty())
        assertFalse(row.excluded)
        assertEquals(setOf(AutomaticRole.AppHiding), row.excludedRoles)
        val intent = prepared(base, forgetAppSettings(setOf(bank), self))
        val result = intent.edits.fold(base, ::applyCanonicalEdit)
        assertEquals(intent.candidate, result)
        assertEquals(rule.copy(excluded = rule.excluded - bank), result.settings.russianApps)
        assertTrue(unavailableConfiguredApps(result, setOf(visible), self).isEmpty())
    }
}
