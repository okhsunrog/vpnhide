package dev.okhsunrog.vpnhide.maintenance

import dev.okhsunrog.vpnhide.readBoundedBytes
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit

/** The only process launcher in the APK. No caller-supplied command, URI, executable or arguments. */
internal object RootCoreInstaller {
    private const val TIMEOUT_SECONDS = 150L

    fun submit(
        manager: RootManager,
        archive: VerifiedCoreArchive,
    ): InstallResult {
        val child =
            try {
                ProcessBuilder("su", "-c", installCommand(manager, archive.file))
                    .redirectInput(File("/dev/null"))
                    .redirectError(File("/dev/null"))
                    .start()
            } catch (_: IllegalArgumentException) {
                return InstallResult.Refused
            } catch (_: SecurityException) {
                return InstallResult.RootUnavailable
            } catch (_: IOException) {
                return InstallResult.RootUnavailable
            }
        return try {
            if (!child.waitFor(TIMEOUT_SECONDS, TimeUnit.SECONDS)) {
                child.destroy()
                InstallResult.Unknown
            } else {
                val marker =
                    child.inputStream
                        .use { it.readBoundedBytes(64) }
                        ?.decodeToString()
                        ?.trim()
                installResult(marker, child.exitValue())
            }
        } catch (_: IOException) {
            InstallResult.Unknown
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            InstallResult.Unknown
        } finally {
            val _ = runCatching { child.inputStream.close() }
        }
    }
}

/**
 * The APK owns the private cache and only accepts a descriptor-derived filename.
 * Allow no shell metacharacters, including in the storage prefix. Nothing from
 * the manager's installation logs is interpreted or stored.
 */
internal fun installCommand(
    manager: RootManager,
    file: File,
): String {
    val path = file.canonicalPath
    require(path == file.absolutePath && path.matches(Regex("/[a-zA-Z0-9._/-]+/cache/core-install/[a-f0-9]{64}/vpnhide-core[.]zip")))
    val binary =
        when (manager) {
            RootManager.KernelSu,
            RootManager.KernelSuNext,
            RootManager.KowSu,
            RootManager.SukiSuNova,
            RootManager.BakaSu,
            -> "/data/adb/ksud"

            RootManager.APatch, RootManager.FolkPatch -> "/data/adb/apd"

            RootManager.Magisk -> "/data/adb/magisk/magisk"
        }
    val args = if (manager == RootManager.Magisk) "--install-module" else "module install"
    // A previous invocation can outlive the APK. Do not overwrite that pending
    // work or infer success from the existence of a staging directory.
    return """
        [ "$(/system/bin/id -u)" = 0 ] || exit 1
        [ -x "$binary" ] || { echo missing; exit 1; }
        if [ -e /data/adb/modules_update/vpnhide_core ] || [ -e /data/adb/modules/vpnhide_core/update ] || [ -e /data/adb/modules/vpnhide_core/remove ]; then
            echo pending
            exit 1
        fi
        cd / || exit 1
        export BOOTMODE=true
        echo dispatch
        exec "$binary" $args '$path' >/dev/null 2>&1
        """.trimIndent()
}

internal fun installResult(
    marker: String?,
    exit: Int,
): InstallResult =
    when (marker) {
        "dispatch" -> if (exit == 0) InstallResult.Submitted else InstallResult.Unknown
        "pending" -> InstallResult.Pending
        "missing" -> InstallResult.ManagerUnavailable
        "" -> if (exit != 0) InstallResult.RootUnavailable else InstallResult.Unknown
        else -> InstallResult.Unknown
    }
