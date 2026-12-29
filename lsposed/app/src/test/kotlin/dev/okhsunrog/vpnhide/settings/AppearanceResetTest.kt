package dev.okhsunrog.vpnhide.settings

import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.floatPreferencesKey
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.mutablePreferencesOf
import androidx.datastore.preferences.core.stringPreferencesKey
import org.junit.Assert.assertEquals
import org.junit.Test

class AppearanceResetTest {
    @Test
    fun `reset clears only appearance and interaction without changing consent or tools`() {
        val prefs =
            mutablePreferencesOf(
                booleanPreferencesKey("background_update_checks") to true,
                booleanPreferencesKey("agent_control_enabled") to true,
                booleanPreferencesKey("legacy_import_dismissed") to true,
                booleanPreferencesKey("suppress_changelog") to true,
                stringPreferencesKey("new_key") to "keep me",
            )
        val keep = prefs.toPreferences()
        prefs[booleanPreferencesKey("dynamic_color")] = false
        prefs[booleanPreferencesKey("amoled")] = true
        prefs[floatPreferencesKey("contrast")] = 0.5f
        prefs[longPreferencesKey("seed_color")] = 120L
        prefs[intPreferencesKey("corner_style")] = 1
        prefs[intPreferencesKey("theme_mode")] = 2
        prefs[booleanPreferencesKey("animations_enabled")] = false
        prefs[booleanPreferencesKey("haptics_enabled")] = false
        prefs[booleanPreferencesKey("full_protection_role_labels")] = false

        SettingsRepository.resetAppearance(prefs)
        assertEquals(keep, prefs)
        SettingsRepository.resetAppearance(prefs)
        assertEquals(keep, prefs)
    }
}
