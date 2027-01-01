package dev.okhsunrog.vpnhide

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import dev.okhsunrog.vpnhide.core.CorePaths
import dev.okhsunrog.vpnhide.settings.AppSettings
import dev.okhsunrog.vpnhide.settings.SettingsRepository
import dev.okhsunrog.vpnhide.startup.MainActivity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import uniffi.vpnhide_core_ffi.AvailableUpdate
import uniffi.vpnhide_core_ffi.UpdateTarget
import uniffi.vpnhide_core_ffi.readRunningCoreBuild
import java.util.concurrent.TimeUnit

private const val TAG = LogTags.UPDATE
private const val UPDATE_WORK_NAME = "vpnhide_background_update_check"
private const val UPDATE_NOTIFICATION_CHANNEL_ID = "vpnhide_updates"
private const val UPDATE_NOTIFICATION_ID = 1001

internal object BackgroundUpdateChecks {
    fun sync(
        context: Context,
        settings: AppSettings,
    ) {
        val appContext = context.applicationContext
        if (settings.backgroundUpdateChecksConfigured && settings.backgroundUpdateChecksEnabled) {
            schedule(appContext)
        } else {
            cancel(appContext)
        }
    }

    fun schedule(context: Context) {
        val request =
            PeriodicWorkRequestBuilder<BackgroundUpdateCheckWorker>(1, TimeUnit.DAYS)
                .setConstraints(
                    Constraints
                        .Builder()
                        .setRequiredNetworkType(NetworkType.CONNECTED)
                        .build(),
                ).build()

        WorkManager
            .getInstance(context.applicationContext)
            .enqueueUniquePeriodicWork(
                UPDATE_WORK_NAME,
                ExistingPeriodicWorkPolicy.UPDATE,
                request,
            )
    }

    fun cancel(context: Context) {
        WorkManager
            .getInstance(context.applicationContext)
            .cancelUniqueWork(UPDATE_WORK_NAME)
    }
}

internal fun shouldRequestUpdateNotificationPermission(context: Context): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
        PackageManager.PERMISSION_GRANTED

internal fun canPostUpdateNotifications(context: Context): Boolean =
    !shouldRequestUpdateNotificationPermission(context) &&
        NotificationManagerCompat.from(context).areNotificationsEnabled()

class BackgroundUpdateCheckWorker(
    appContext: Context,
    params: WorkerParameters,
) : CoroutineWorker(appContext, params) {
    override suspend fun doWork(): Result {
        val repository = SettingsRepository(applicationContext)
        if (!canPostUpdateNotifications(applicationContext)) return Result.success()
        val enabled = runCatching { repository.settings.first().backgroundUpdateChecksEnabled }.getOrDefault(false)
        if (!enabled) return Result.success()

        withContext(Dispatchers.IO) { fetchRelease() }?.use { feed ->
            val update = CoreSessions.updates.value
            val runningCore =
                if (update.current) {
                    update.state?.coreBuild
                } else {
                    readRunningCoreBuild(CorePaths.socket(applicationContext))
                }
            // Reuse a known reboot requirement without starting a root probe on a cold job.
            val module =
                DashboardCache.current.value
                    ?.value
                    ?.modules
                    ?.ports
                    ?.state
            val previous = runCatching { repository.lastNotifiedUpdateVersion() }.getOrElse { return@use }
            val info = feed.notification(BuildConfig.VERSION_NAME, coreVersionForUpdate(runningCore, module), previous) ?: return@use
            if (showUpdateNotification(applicationContext, info)) {
                // Finish the DataStore write before WorkManager can tear down the process.
                val _ = runCatching { repository.setLastNotifiedUpdateVersion(info.notificationKey) }
            }
        }
        return Result.success()
    }
}

@SuppressLint("MissingPermission")
private fun showUpdateNotification(
    context: Context,
    info: AvailableUpdate,
): Boolean {
    val localized = ContextCompat.getContextForLanguage(context)
    ensureUpdateNotificationChannel(localized)
    val intent =
        if (info.target == UpdateTarget.CORE) {
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        } else {
            Intent(Intent.ACTION_VIEW, Uri.parse(info.url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    val pendingIntent =
        PendingIntent.getActivity(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    val notification =
        NotificationCompat
            .Builder(context, UPDATE_NOTIFICATION_CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher_monochrome)
            .setContentTitle(localized.getString(R.string.update_notification_title))
            .setContentText(localized.updateDescription(info))
            .setStyle(
                NotificationCompat.BigTextStyle().bigText(
                    localized.updateDescription(info),
                ),
            ).setContentIntent(pendingIntent)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .build()

    return runCatching {
        NotificationManagerCompat.from(context).notify(UPDATE_NOTIFICATION_ID, notification)
        true
    }.getOrElse { error ->
        VpnHideLog.d(TAG, "Failed to show update notification: ${error.message}")
        false
    }
}

private fun ensureUpdateNotificationChannel(context: Context) {
    val manager = context.getSystemService(NotificationManager::class.java)
    val channel =
        NotificationChannel(
            UPDATE_NOTIFICATION_CHANNEL_ID,
            context.getString(R.string.update_notification_channel_name),
            NotificationManager.IMPORTANCE_DEFAULT,
        ).apply {
            description = context.getString(R.string.update_notification_channel_description)
        }
    manager.createNotificationChannel(channel)
}
