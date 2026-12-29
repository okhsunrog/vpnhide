package dev.okhsunrog.vpnhide.settings

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import dev.okhsunrog.vpnhide.CanonicalConfigRepository
import dev.okhsunrog.vpnhide.ConfigCompletion
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.ui.components.ButtonSpinner
import kotlinx.coroutines.launch

private fun requestApkRemoval(context: Context): Boolean =
    runCatching {
        context.startActivity(Intent(Intent.ACTION_DELETE, Uri.fromParts("package", context.packageName, null)))
    }.isSuccess

/** A rotation must never submit a second deletion or lose the Android confirmation. */
internal class RemovalViewModel : ViewModel() {
    var progress by mutableStateOf<RemovalPrompt?>(null)
        private set

    fun confirm() {
        if (progress != null) return
        progress = RemovalPrompt(R.string.reset_running, RemovalAction.Wait)
        viewModelScope.launch {
            val reply = CanonicalConfigRepository.commit(removalMutation())
            progress = removalPrompt(CanonicalConfigRepository.state.value, reply)
        }
    }

    fun dismiss() {
        if (progress?.action == RemovalAction.Close) progress = null
    }

    fun launchFailed() {
        progress = RemovalPrompt(R.string.reset_manual_apk)
    }
}

@Composable
internal fun RemovalDialog(dismiss: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current as ViewModelStoreOwner
    val model = ViewModelProvider(owner)[RemovalViewModel::class.java]
    val view by CanonicalConfigRepository.state.collectAsStateWithLifecycle()
    val prompt = model.progress ?: removalPrompt(view, null)
    val close = {
        if (prompt.action != RemovalAction.Wait) {
            model.dismiss()
            dismiss()
        }
    }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.reset_button)) },
        text = { Text(stringResource(prompt.message)) },
        confirmButton = {
            when (prompt.action) {
                RemovalAction.Wait -> {
                    ButtonSpinner()
                }

                RemovalAction.UninstallApk -> {
                    TextButton(onClick = { if (!requestApkRemoval(context)) model.launchFailed() }) {
                        Text(stringResource(R.string.reset_uninstall))
                    }
                }

                RemovalAction.Confirm -> {
                    TextButton(onClick = model::confirm) {
                        Text(stringResource(R.string.reset_confirm), color = MaterialTheme.colorScheme.error)
                    }
                }

                RemovalAction.Close -> {}
            }
        },
        dismissButton = {
            if (prompt.action != RemovalAction.Wait) {
                TextButton(onClick = close) {
                    Text(stringResource(if (prompt.action == RemovalAction.Confirm) R.string.btn_cancel else R.string.reset_close))
                }
            }
        },
    )
}
