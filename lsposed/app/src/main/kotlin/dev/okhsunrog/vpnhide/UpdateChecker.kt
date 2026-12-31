package dev.okhsunrog.vpnhide

import android.content.Context
import org.json.JSONObject
import uniffi.vpnhide_core_ffi.AvailableUpdate
import uniffi.vpnhide_core_ffi.PublishedRelease
import uniffi.vpnhide_core_ffi.UpdateTarget
import uniffi.vpnhide_core_ffi.parsePublishedRelease
import uniffi.vpnhide_core_ffi.publicReleaseFeedUrl
import uniffi.vpnhide_core_ffi.releaseFeedLimit
import java.net.HttpURLConnection
import java.net.URL
import uniffi.vpnhide_core_ffi.coreRecoveryUrl as nativeRecoveryUrl

private const val TAG = LogTags.UPDATE
private const val PREFS_NAME = "vpnhide_prefs"
private const val KEY_LAST_SEEN_VERSION = "last_seen_version"

data class ChangelogData(
    val history: List<ChangelogEntry>,
)

data class ChangelogEntry(
    val version: String,
    val sections: List<ChangelogSection>,
)

data class ChangelogSection(
    val type: String,
    val items: List<BilingualItem>,
)

data class BilingualItem(
    val en: String,
    val ru: String,
)

internal fun normalizeVersion(version: String): String = version.trim().removePrefix("v")

/** A manager has already staged Core. Wait for reboot before offering another ZIP.
 * The staged module.prop is not proof of the build that is running. */
internal val ModuleState?.coreUpdatePending: Boolean
    get() = this is ModuleState.Installed && pendingReboot

internal fun coreVersionForUpdate(
    runningVersion: String?,
    module: ModuleState?,
): String? = runningVersion.takeUnless { module.coreUpdatePending }

/** A development snapshot can share a base tag with a release lacking Core.
 * When RPC is incompatible either component can be older. Offer the pair
 * instead of directing the user to replace a potentially newer Core. */
internal fun coreRecoveryUrl(
    appVersion: String,
    needsPair: Boolean,
): String? =
    try {
        nativeRecoveryUrl(appVersion, needsPair)
    } catch (_: LinkageError) {
        null
    }

// Hooks live in system_server until reboot. Include development suffixes when
// a current measurement of the loaded hook code is unavailable.
internal fun versionsMismatchFull(
    moduleVersion: String?,
    appVersion: String,
): Boolean {
    if (moduleVersion == null) return false
    return normalizeVersion(moduleVersion) != normalizeVersion(appVersion)
}

/**
 * Only metadata is fetched here. A missing feed, malformed response or network
 * failure must leave the last successful foreground announcement untouched.
 */
internal fun fetchRelease(open: (String) -> HttpURLConnection = { URL(it).openConnection() as HttpURLConnection }): PublishedRelease? =
    try {
        val conn = open(publicReleaseFeedUrl())
        try {
            conn.setRequestProperty("User-Agent", "vpnhide-android")
            conn.setRequestProperty("Accept", "application/json")
            conn.connectTimeout = 5_000
            conn.readTimeout = 5_000
            conn.instanceFollowRedirects = false
            if (conn.responseCode == HttpURLConnection.HTTP_OK) {
                conn.inputStream.use { it.readBoundedBytes(releaseFeedLimit().toInt()) }?.let(::parsePublishedRelease)
            } else {
                VpnHideLog.d(TAG, "Update feed returned ${conn.responseCode}")
                null
            }
        } finally {
            conn.disconnect()
        }
    } catch (e: Exception) {
        VpnHideLog.d(TAG, "Update check failed: ${e.message}")
        null
    } catch (_: LinkageError) {
        null
    }

internal fun Context.updateDescription(update: AvailableUpdate): String =
    when (update.target) {
        UpdateTarget.APK -> getString(R.string.update_available_apk, update.apkVersion)
        UpdateTarget.CORE -> getString(R.string.update_available_core, update.coreVersion)
        UpdateTarget.BOTH -> getString(R.string.update_available_pair, update.apkVersion, update.coreVersion)
    }

/** Parse bundled changelog.json from assets. */
fun loadChangelog(context: Context): ChangelogData? =
    try {
        val json =
            context.assets
                .open("changelog.json")
                .bufferedReader()
                .readText()
        val obj = JSONObject(json)
        val history =
            obj.optJSONArray("history")?.let { arr ->
                (0 until arr.length()).map { parseChangelogEntry(arr.getJSONObject(it)) }
            } ?: emptyList()
        ChangelogData(history = history)
    } catch (e: Exception) {
        VpnHideLog.w(TAG, "Failed to load changelog: ${e.message}")
        null
    }

private fun parseChangelogEntry(obj: JSONObject): ChangelogEntry {
    val sections = obj.getJSONArray("sections")
    val sectionList =
        (0 until sections.length()).map { i ->
            val section = sections.getJSONObject(i)
            val items = section.getJSONArray("items")
            ChangelogSection(
                type = section.getString("type"),
                items =
                    (0 until items.length()).map { j ->
                        val item = items.getJSONObject(j)
                        BilingualItem(
                            en = item.getString("en"),
                            ru = item.getString("ru"),
                        )
                    },
            )
        }
    return ChangelogEntry(
        version = obj.getString("version"),
        sections = sectionList,
    )
}

fun shouldShowChangelog(context: Context): Boolean {
    val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    val lastSeen = prefs.getString(KEY_LAST_SEEN_VERSION, null)
    return lastSeen != BuildConfig.VERSION_NAME
}

fun markChangelogSeen(context: Context) {
    context
        .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .edit()
        .putString(KEY_LAST_SEEN_VERSION, BuildConfig.VERSION_NAME)
        .apply()
}
