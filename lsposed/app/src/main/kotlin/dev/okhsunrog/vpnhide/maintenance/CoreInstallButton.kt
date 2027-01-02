package dev.okhsunrog.vpnhide.maintenance

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.okhsunrog.vpnhide.BuildConfig
import dev.okhsunrog.vpnhide.CoreSessions
import dev.okhsunrog.vpnhide.DashboardCache
import dev.okhsunrog.vpnhide.ModuleState
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.ReadReason
import dev.okhsunrog.vpnhide.coreUpdatePending
import dev.okhsunrog.vpnhide.settings.CoreInstallMethod
import dev.okhsunrog.vpnhide.settings.CoreInstallMethodButton
import dev.okhsunrog.vpnhide.settings.CoreInstallMethodSheet
import dev.okhsunrog.vpnhide.settings.LocalSettingsState
import dev.okhsunrog.vpnhide.ui.components.EnhancedButton
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class InstallResult(
    val message: Int,
) {
    ManagerUnavailable(R.string.core_install_unsupported),
    RootUnavailable(R.string.core_install_no_root),
    Refused(R.string.core_install_refused),
    DownloadFailed(R.string.core_install_unavailable),
    ManagerOpened(R.string.core_install_opened),
    ManagerStaged(R.string.core_install_staged),
    Submitted(R.string.core_install_submitted),
    Pending(R.string.core_install_pending),
    Unknown(R.string.core_install_unknown),
}

/** A staging marker suppresses the fallback download. Only the manager can report success. */
internal fun InstallResult.onUpdateReturn(module: ModuleState?): InstallResult =
    if (this == InstallResult.ManagerOpened && module.coreUpdatePending) InstallResult.ManagerStaged else this

@Composable
internal fun CoreInstallButton(source: CoreSource) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    val method = LocalSettingsState.current.coreInstallMethod
    val update by CoreSessions.updates.collectAsStateWithLifecycle()
    val stage = update.state?.maintenance?.stage
    if (!stage.installerAvailable()) return

    var installed by remember { mutableStateOf<List<RootManager>?>(null) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        scope.launch {
            installed = withContext(Dispatchers.IO) { RootManager.entries.filter { it.installed(context.packageManager) } }
        }
    }
    key(source, method) {
        var choose by rememberSaveable { mutableStateOf(false) }
        val choices = installed?.let { managerChoices(method, it) }.orEmpty()

        fun install(manager: RootManager?) {
            choose = false
            scope.launch { CoreInstallation.start(source, method, manager, context, owner.lifecycle) }
        }

        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
            CoreInstallMethodButton(choices.singleOrNull()?.title)
            EnhancedButton(
                enabled = installed != null && CoreInstallation.progress == null,
                modifier = Modifier.fillMaxWidth(),
                onClick = {
                    if (choices.size > 1) choose = true else install(choices.singleOrNull())
                },
            ) {
                Text(stringResource(installLabel(source, method)))
            }
        }
        if (choose && installed != null) {
            AlertDialog(
                onDismissRequest = { choose = false },
                title = { Text(stringResource(R.string.core_install_select)) },
                text = {
                    Column(Modifier.verticalScroll(rememberScrollState())) {
                        choices.forEach { manager ->
                            TextButton(onClick = { install(manager) }) { Text(manager.title) }
                        }
                    }
                },
                confirmButton = {
                    TextButton(onClick = { choose = false }) { Text(stringResource(R.string.btn_cancel)) }
                },
            )
        }
    }
}

internal fun installLabel(
    source: CoreSource,
    method: CoreInstallMethod,
): Int =
    when (method) {
        CoreInstallMethod.ROOT_MANAGER -> if (source is CoreSource.Update) R.string.core_install_update else R.string.core_install_start
        CoreInstallMethod.DIRECT_ROOT -> if (source is CoreSource.Update) R.string.core_update_root else R.string.core_install_root
    }

private sealed interface InstallProgress {
    data class Downloading(
        val job: Job,
    ) : InstallProgress

    data object Installing : InstallProgress

    data class Finished(
        val result: InstallResult,
        val manualUrl: String,
        val update: Boolean,
    ) : InstallProgress
}

/** One foreground submission across all entry points. No persisted requests or replay on resume. */
private object CoreInstallation {
    var progress by mutableStateOf<InstallProgress?>(null)
        private set

    fun dismiss() {
        if (progress is InstallProgress.Finished) progress = null
    }

    suspend fun start(
        source: CoreSource,
        method: CoreInstallMethod,
        manager: RootManager?,
        context: Context,
        lifecycle: Lifecycle,
    ) {
        if (progress != null) return
        val download = InstallProgress.Downloading(currentCoroutineContext().job)
        progress = download
        var url = source.zipUrl
        val result =
            try {
                val selected = withContext(Dispatchers.IO) { source.forInstall(BuildConfig.VERSION_NAME) }
                url = selected.zipUrl
                if (manager == null || (method == CoreInstallMethod.ROOT_MANAGER && !manager.canOpen(context.packageManager))) {
                    InstallResult.ManagerUnavailable
                } else {
                    val archive =
                        withContext(Dispatchers.IO) {
                            VerifiedCoreArchive.download(
                                context.cacheDir,
                                selected,
                                { context.assets.open("maintenance/core-target.json") },
                            )
                        }
                    currentCoroutineContext().ensureActive()
                    if (!lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return
                    val maintenance =
                        CoreSessions.updates.value.state
                            ?.maintenance
                    if (!maintenance?.stage.installerAvailable()) return
                    submit(method, manager, archive, context)
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: InvalidCoreDownload) {
                InstallResult.Refused
            } catch (_: Exception) {
                if (progress == InstallProgress.Installing) InstallResult.Unknown else InstallResult.DownloadFailed
            } finally {
                if (progress == download) progress = null
            }
        progress = InstallProgress.Finished(result, url, source is CoreSource.Update)
    }

    private suspend fun submit(
        method: CoreInstallMethod,
        manager: RootManager,
        archive: VerifiedCoreArchive,
        context: Context,
    ): InstallResult =
        when (method) {
            CoreInstallMethod.ROOT_MANAGER -> {
                runCatching { manager.open(context, archive) }.fold(
                    onSuccess = { InstallResult.ManagerOpened },
                    onFailure = { InstallResult.ManagerUnavailable },
                )
            }

            CoreInstallMethod.DIRECT_ROOT -> {
                progress = InstallProgress.Installing
                // The manager can finish after the Activity goes away. Keep the
                // busy state until the same command returns, even on rotation.
                withContext(NonCancellable) {
                    withContext(Dispatchers.IO) { RootCoreInstaller.submit(manager, archive) }
                }
            }
        }
}

@Composable
internal fun CoreInstallFeedback() {
    var chooseMethod by rememberSaveable { mutableStateOf(false) }
    if (chooseMethod) CoreInstallMethodSheet { chooseMethod = false }
    when (val state = CoreInstallation.progress) {
        null -> {}

        is InstallProgress.Downloading -> {
            InstallProgressDialog { state.job.cancel() }
        }

        InstallProgress.Installing -> {
            InstallProgressDialog(null)
        }

        is InstallProgress.Finished -> {
            InstallPrompt(state) {
                CoreInstallation.dismiss()
                chooseMethod = true
            }
        }
    }
}

@Composable
private fun InstallProgressDialog(cancel: (() -> Unit)?) {
    AlertDialog(
        onDismissRequest = { cancel?.invoke() },
        title = { Text(stringResource(if (cancel == null) R.string.core_install_running else R.string.core_install_downloading)) },
        text = { LinearProgressIndicator() },
        confirmButton = {
            if (cancel != null) TextButton(onClick = cancel) { Text(stringResource(R.string.btn_cancel)) }
        },
    )
}

@Composable
private fun InstallPrompt(
    state: InstallProgress.Finished,
    changeMethod: () -> Unit,
) {
    val handler = LocalUriHandler.current
    val result =
        if (state.update) {
            val dashboard by DashboardCache.state.collectAsStateWithLifecycle()
            state.result.onUpdateReturn(dashboard?.ports)
        } else {
            state.result
        }
    // A manager can open and return without installing anything. Refresh
    // existing module facts without starting a self-test or another install.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        if (state.update &&
            state.result in setOf(InstallResult.ManagerOpened, InstallResult.Submitted, InstallResult.Pending, InstallResult.Unknown)
        ) {
            DashboardCache.refreshRetained(ReadReason.Background)
        }
    }
    AlertDialog(
        onDismissRequest = CoreInstallation::dismiss,
        text = { Text(stringResource(result.message)) },
        confirmButton = {
            TextButton(onClick = CoreInstallation::dismiss) { Text(stringResource(R.string.config_close)) }
        },
        dismissButton = {
            if (result == InstallResult.ManagerUnavailable || result == InstallResult.RootUnavailable) {
                TextButton(onClick = changeMethod) { Text(stringResource(R.string.core_method_change)) }
            }
            if (result == InstallResult.ManagerUnavailable || result == InstallResult.ManagerOpened ||
                result == InstallResult.RootUnavailable
            ) {
                TextButton(onClick = {
                    val _ = runCatching { handler.openUri(state.manualUrl) }
                    CoreInstallation.dismiss()
                }) {
                    Text(stringResource(R.string.core_install_manual))
                }
            }
        },
    )
}
