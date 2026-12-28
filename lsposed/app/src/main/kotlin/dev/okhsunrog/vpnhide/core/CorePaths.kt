package dev.okhsunrog.vpnhide.core

import android.content.Context
import java.io.File

/**
 * Core module paths. The app reaches core over a socket core binds inside the app's own
 * device-encrypted data dir (owned by the app uid, labelled like the dir), so the app needs no
 * root and no other app can reach or probe it. Kept in sync with core-daemon `app_socket`
 * (`SOCKET_NAME`).
 */
object CorePaths {
    const val SOCKET_NAME = "vpnhide-core.sock"
    const val MODULE_DIR = "/data/adb/modules/vpnhide_core"

    // Core uses the same device-protected app directory for RPC and file exports.
    private fun dataDirectory(context: Context): File =
        context.applicationInfo.deviceProtectedDataDir?.let(::File) ?: context.createDeviceProtectedStorageContext().dataDir

    fun socket(context: Context): String = File(dataDirectory(context), SOCKET_NAME).absolutePath

    fun exportDirectory(context: Context): File = File(dataDirectory(context), "vpnhide-core-export")
}
