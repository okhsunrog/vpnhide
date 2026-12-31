package dev.okhsunrog.vpnhide.settings

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.MutablePreferences
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.floatPreferencesKey
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

/**
 * Single DataStore for all UI/appearance preferences.
 *
 * Lives separately from the canonical config's `debugSwitch` (a stealth-sensitive
 * runtime flag owned by the config coordinator). These local preferences are
 * available before Core is installed or reachable.
 */
private val Context.uiSettingsStore: DataStore<Preferences> by preferencesDataStore(name = "ui_settings")

class SettingsRepository(
    private val context: Context,
) {
    companion object {
        internal fun installMethod(prefs: Preferences): CoreInstallMethod =
            if (prefs[Keys.CORE_INSTALL_METHOD] == CoreInstallMethod.DIRECT_ROOT.name) {
                CoreInstallMethod.DIRECT_ROOT
            } else {
                CoreInstallMethod.ROOT_MANAGER
            }

        // Consent, developer switches and one-time prompts live in the same store.
        internal fun resetAppearance(prefs: MutablePreferences) {
            prefs.remove(Keys.DYNAMIC_COLOR)
            prefs.remove(Keys.AMOLED)
            prefs.remove(Keys.CONTRAST)
            prefs.remove(Keys.SEED)
            prefs.remove(Keys.CORNER_STYLE)
            prefs.remove(Keys.THEME_MODE)
            prefs.remove(Keys.ANIMATIONS)
            prefs.remove(Keys.HAPTICS)
            prefs.remove(Keys.FULL_PROTECTION_ROLE_LABELS)
        }

        @Volatile private var processInstance: SettingsRepository? = null

        fun forProcess(context: Context): SettingsRepository =
            processInstance ?: synchronized(this) {
                processInstance ?: SettingsRepository(context.applicationContext).also { processInstance = it }
            }
    }

    // Cosmetic writes and reads outlive Activity recreation; DataStore still serializes edits.
    internal val uiScope by lazy { CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate) }
    internal val uiState by lazy { SettingsStateOwner(settings, uiScope) }

    private object Keys {
        val DYNAMIC_COLOR = booleanPreferencesKey("dynamic_color")
        val AMOLED = booleanPreferencesKey("amoled")
        val CONTRAST = floatPreferencesKey("contrast")
        val SEED = longPreferencesKey("seed_color")
        val CORNER_STYLE = intPreferencesKey("corner_style")
        val THEME_MODE = intPreferencesKey("theme_mode")
        val ANIMATIONS = booleanPreferencesKey("animations_enabled")
        val HAPTICS = booleanPreferencesKey("haptics_enabled")
        val FULL_PROTECTION_ROLE_LABELS = booleanPreferencesKey("full_protection_role_labels")
        val BACKGROUND_UPDATE_CHECKS = booleanPreferencesKey("background_update_checks")
        val CORE_INSTALL_METHOD = stringPreferencesKey("core_install_method")
        val AGENT_CONTROL = booleanPreferencesKey("agent_control_enabled")
        val SETTINGS_HINT_SEEN = booleanPreferencesKey("settings_hint_seen")

        // The two developer switches below were one toggle ("hide version and
        // changelog notices") until they were split. LEGACY_DEVELOPER_NOTICES is
        // that old key: it seeds both until each is set on its own, so a
        // developer who had it on does not get the noise back after an update.
        val LEGACY_DEVELOPER_NOTICES = booleanPreferencesKey("suppress_version_warnings")
        val SUPPRESS_CHANGELOG = booleanPreferencesKey("suppress_changelog")
        val IGNORE_VERSION_MISMATCH = booleanPreferencesKey("ignore_version_mismatch")
        val DONATE_PROMPT_DISMISSED = booleanPreferencesKey("donate_prompt_dismissed")
        val LEGACY_IMPORT_DISMISSED = booleanPreferencesKey("legacy_import_dismissed")

        // Worker-internal state (not a user-facing setting, so not surfaced in
        // AppSettings): the last release the background update worker already
        // notified about, so it doesn't re-notify for the same version.
        val LAST_NOTIFIED_UPDATE_VERSION = stringPreferencesKey("last_notified_update_version")
    }

    val settings: Flow<AppSettings> =
        context.uiSettingsStore.data.map { p ->
            val defaults = AppSettings()
            AppSettings(
                dynamicColor = p[Keys.DYNAMIC_COLOR] ?: defaults.dynamicColor,
                amoled = p[Keys.AMOLED] ?: defaults.amoled,
                contrast = p[Keys.CONTRAST] ?: defaults.contrast,
                seedColor = p[Keys.SEED] ?: defaults.seedColor,
                cornerStyle = p[Keys.CORNER_STYLE]?.let { CornerStyle.entries.getOrNull(it) } ?: defaults.cornerStyle,
                themeMode = p[Keys.THEME_MODE]?.let { ThemeMode.entries.getOrNull(it) } ?: defaults.themeMode,
                animationsEnabled = p[Keys.ANIMATIONS] ?: defaults.animationsEnabled,
                hapticsEnabled = p[Keys.HAPTICS] ?: defaults.hapticsEnabled,
                fullProtectionRoleLabels =
                    p[Keys.FULL_PROTECTION_ROLE_LABELS] ?: defaults.fullProtectionRoleLabels,
                backgroundUpdateChecksConfigured = Keys.BACKGROUND_UPDATE_CHECKS in p,
                backgroundUpdateChecksEnabled =
                    p[Keys.BACKGROUND_UPDATE_CHECKS] ?: defaults.backgroundUpdateChecksEnabled,
                coreInstallMethod = installMethod(p),
                agentControlEnabled = p[Keys.AGENT_CONTROL] ?: defaults.agentControlEnabled,
                settingsHintSeen = p[Keys.SETTINGS_HINT_SEEN] ?: defaults.settingsHintSeen,
                suppressChangelog =
                    p[Keys.SUPPRESS_CHANGELOG] ?: p[Keys.LEGACY_DEVELOPER_NOTICES] ?: defaults.suppressChangelog,
                ignoreVersionMismatch =
                    p[Keys.IGNORE_VERSION_MISMATCH]
                        ?: p[Keys.LEGACY_DEVELOPER_NOTICES]
                        ?: defaults.ignoreVersionMismatch,
                donatePromptDismissed =
                    p[Keys.DONATE_PROMPT_DISMISSED] ?: defaults.donatePromptDismissed,
                legacyImportDismissed =
                    p[Keys.LEGACY_IMPORT_DISMISSED] ?: defaults.legacyImportDismissed,
            )
        }

    suspend fun resetAppearance() = edit(Companion::resetAppearance)

    suspend fun setDynamicColor(value: Boolean) = edit { it[Keys.DYNAMIC_COLOR] = value }

    suspend fun setAmoled(value: Boolean) = edit { it[Keys.AMOLED] = value }

    suspend fun setContrast(value: Float) = edit { it[Keys.CONTRAST] = value }

    suspend fun setSeedColor(value: Long) = edit { it[Keys.SEED] = value }

    suspend fun setCornerStyle(value: CornerStyle) = edit { it[Keys.CORNER_STYLE] = value.ordinal }

    suspend fun setThemeMode(value: ThemeMode) = edit { it[Keys.THEME_MODE] = value.ordinal }

    suspend fun setAnimationsEnabled(value: Boolean) = edit { it[Keys.ANIMATIONS] = value }

    suspend fun setHapticsEnabled(value: Boolean) = edit { it[Keys.HAPTICS] = value }

    suspend fun setFullProtectionRoleLabels(value: Boolean) = edit { it[Keys.FULL_PROTECTION_ROLE_LABELS] = value }

    suspend fun setBackgroundUpdateChecksEnabled(value: Boolean) = edit { it[Keys.BACKGROUND_UPDATE_CHECKS] = value }

    suspend fun setCoreInstallMethod(value: CoreInstallMethod) = edit { it[Keys.CORE_INSTALL_METHOD] = value.name }

    suspend fun setAgentControlEnabled(value: Boolean) = edit { it[Keys.AGENT_CONTROL] = value }

    suspend fun setSettingsHintSeen(value: Boolean) = edit { it[Keys.SETTINGS_HINT_SEEN] = value }

    suspend fun setSuppressChangelog(value: Boolean) = edit { it[Keys.SUPPRESS_CHANGELOG] = value }

    suspend fun setIgnoreVersionMismatch(value: Boolean) = edit { it[Keys.IGNORE_VERSION_MISMATCH] = value }

    suspend fun setDonatePromptDismissed(value: Boolean) = edit { it[Keys.DONATE_PROMPT_DISMISSED] = value }

    suspend fun setLegacyImportDismissed(value: Boolean) = edit { it[Keys.LEGACY_IMPORT_DISMISSED] = value }

    /** Last release the background update worker has already notified about, if any. */
    suspend fun lastNotifiedUpdateVersion(): String? =
        context.uiSettingsStore.data
            .map { it[Keys.LAST_NOTIFIED_UPDATE_VERSION] }
            .first()

    suspend fun setLastNotifiedUpdateVersion(value: String) = edit { it[Keys.LAST_NOTIFIED_UPDATE_VERSION] = value }

    private suspend fun edit(block: (MutablePreferences) -> Unit) {
        context.uiSettingsStore.edit(block)
    }
}
