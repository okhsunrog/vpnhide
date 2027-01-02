package dev.okhsunrog.vpnhide.maintenance

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import androidx.core.content.FileProvider
import dev.okhsunrog.vpnhide.settings.CoreInstallMethod

/**
 * Manager-specific entry points for the module confirmation screen. Never
 * let the system route a ZIP to a kernel flasher or a generic archive app.
 */
internal enum class RootManager(
    val title: String,
    val packageName: String,
    val moduleActivity: String? = null,
) {
    KernelSu("KernelSU", "me.weishu.kernelsu"),
    KernelSuNext("KernelSU Next", "com.rifsxd.ksunext", "com.rifsxd.ksunext.FlashModule"),

    // Both FlashModule and FlashAnyKernel accept ZIPs. KowSU retains the
    // original KernelSU activity namespace under its own application ID.
    KowSu("KowSU", "com.kowx712.supermanager", "me.weishu.kernelsu.FlashModule"),
    SukiSuNova("SukiSU-Nova", "com.sukisu.nova"),
    BakaSu("BakaSU", "com.resukisu.resukisu"),
    Magisk("Magisk", "com.topjohnwu.magisk"),
    APatch("APatch", "me.bmax.apatch"),
    FolkPatch("FolkPatch", "me.yuki.folk"),
    ;

    private fun intent(uri: Uri): Intent {
        val intent =
            if (this == Magisk) {
                Intent("com.topjohnwu.magisk.intent.FLASH")
                    .setClassName(packageName, "$packageName.ui.MainActivity")
                    .putExtra("flash_action", "flash")
                    .putExtra("flash_uri", uri.toString())
            } else {
                Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/zip").apply {
                    if (moduleActivity != null) {
                        setClassName(packageName, moduleActivity)
                    } else {
                        setPackage(packageName)
                    }
                }
            }
        intent.clipData = ClipData.newRawUri("VPN Hide Core", uri)
        return intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    @Suppress("DEPRECATION")
    fun installed(pm: PackageManager): Boolean = runCatching { pm.getPackageInfo(packageName, 0) }.isSuccess

    @Suppress("DEPRECATION")
    fun canOpen(pm: PackageManager): Boolean =
        runCatching {
            // Earlier Magisk builds do not offer the external ZIP confirmation
            // tested in 31.1. Leave those installations on the manual path.
            if (this == Magisk && pm.getPackageInfo(packageName, 0).longVersionCode < 31100L) return false
            val sample = Uri.parse("content://dev.okhsunrog.vpnhide.fileprovider/core/vpnhide-core.zip")
            val activity = pm.resolveActivity(intent(sample), PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo
            activity?.packageName == packageName && activity.exported && activity.enabled
        }.getOrDefault(false)

    fun open(
        context: Context,
        archive: VerifiedCoreArchive,
    ) {
        check(canOpen(context.packageManager))
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", archive.file)
        context.startActivity(intent(uri))
    }
}

/** No privileged discovery. An unavailable manager activity says nothing about its CLI. */
internal fun managerChoices(
    method: CoreInstallMethod,
    installed: List<RootManager>,
): List<RootManager> =
    when (method) {
        CoreInstallMethod.ROOT_MANAGER -> installed
        CoreInstallMethod.DIRECT_ROOT -> installed.ifEmpty { RootManager.entries }
    }
