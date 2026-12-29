package dev.okhsunrog.vpnhide.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DeleteForever
import androidx.compose.material.icons.filled.Palette
import androidx.compose.material.icons.filled.RestartAlt
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.okhsunrog.vpnhide.CanonicalConfigRepository
import dev.okhsunrog.vpnhide.CanonicalMutation
import dev.okhsunrog.vpnhide.CoreSessions
import dev.okhsunrog.vpnhide.LocalConfigWriteAccess
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.core.CoreRootEffect
import dev.okhsunrog.vpnhide.nativeStatusSnapshot
import dev.okhsunrog.vpnhide.ui.components.ButtonSpinner
import dev.okhsunrog.vpnhide.ui.components.PreferenceRow
import kotlinx.coroutines.launch
import java.io.IOException

private enum class ResetAction(
    val title: Int,
    val summary: Int,
) {
    Appearance(R.string.reset_appearance, R.string.reset_appearance_summary),
    Rules(R.string.reset_rules, R.string.reset_rules_summary),
    Remove(R.string.reset_button, R.string.reset_button_sub),
}

@Composable
internal fun ResetSettingsSection() {
    var action by rememberSaveable { mutableStateOf<ResetAction?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        SettingsSectionHeader(stringResource(R.string.settings_reset_section))
        ResetAction.entries.forEach { item ->
            PreferenceRow(
                title = stringResource(item.title),
                subtitle = stringResource(item.summary),
                icon =
                    when (item) {
                        ResetAction.Appearance -> Icons.Default.Palette
                        ResetAction.Rules -> Icons.Default.RestartAlt
                        ResetAction.Remove -> Icons.Default.DeleteForever
                    },
                index = item.ordinal,
                count = ResetAction.entries.size,
                onClick = { action = item },
            )
        }
    }
    when (val selected = action) {
        null -> Unit
        ResetAction.Remove -> RemovalDialog { action = null }
        else -> ResetDialog(selected) { action = null }
    }
}

@Composable
private fun ResetDialog(
    action: ResetAction,
    dismiss: () -> Unit,
) {
    val interactor = LocalSettingsInteractor.current
    val checkWrite = LocalConfigWriteAccess.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<Int?>(null) }
    val appearance = action == ResetAction.Appearance
    val prompt = if (appearance) R.string.reset_appearance_prompt else R.string.reset_rules_prompt
    AlertDialog(
        onDismissRequest = { if (!busy) dismiss() },
        title = { Text(stringResource(action.title)) },
        text = { Text(stringResource(message ?: prompt)) },
        confirmButton = {
            if (message != null) {
                TextButton(onClick = dismiss) { Text(stringResource(R.string.reset_close)) }
            } else {
                TextButton(
                    enabled = !busy,
                    onClick = {
                        if (appearance || checkWrite()) {
                            busy = true
                            scope.launch {
                                message = if (appearance) resetAppearance(interactor) else resetRules()
                                busy = false
                                if (message == null) dismiss()
                            }
                        }
                    },
                ) {
                    if (busy) ButtonSpinner() else Text(stringResource(R.string.reset_settings_confirm))
                }
            }
        },
        dismissButton = {
            if (!busy && message == null) {
                TextButton(onClick = dismiss) { Text(stringResource(R.string.btn_cancel)) }
            }
        },
    )
}

private suspend fun resetAppearance(interactor: SettingsInteractor): Int =
    try {
        interactor.resetAppearance()
        R.string.reset_appearance_done
    } catch (_: IOException) {
        R.string.reset_appearance_failed
    }

private suspend fun resetRules(): Int? {
    val result =
        CanonicalConfigRepository.commit(
            CanonicalMutation(emptyList(), protectAllDrafts = true, coupledEffects = listOf(CoreRootEffect.ResetRules)),
        )
    // ConfigFeedbackProvider already renders the coordinator's typed failure or conflict.
    return when {
        result.succeeded -> {
            val paths = resolveFilesystemHidingState(CoreSessions.updates.value.nativeStatusSnapshot())
            resetRulesMessage(paths.status)
        }

        result.operation == null -> {
            R.string.config_unavailable
        }

        else -> {
            null
        }
    }
}
