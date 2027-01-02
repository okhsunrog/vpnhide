package dev.okhsunrog.vpnhide.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.okhsunrog.vpnhide.CanonicalConfigRepository
import dev.okhsunrog.vpnhide.LocalConfigWriteAccess
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.StatusColors
import dev.okhsunrog.vpnhide.picker.AppListCache
import kotlinx.coroutines.launch

@Composable
internal fun UnavailableAppsDialog(
    apps: List<UnavailableConfiguredApp>,
    partial: Boolean,
    onClose: (Int) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val checkWrite = LocalConfigWriteAccess.current
    val loading by AppListCache.loading.collectAsStateWithLifecycle()
    val error by AppListCache.error.collectAsStateWithLifecycle()
    var saving by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    val names = remember(apps) { apps.mapTo(linkedSetOf()) { it.packageName } }
    var checked by remember { mutableStateOf(emptySet<String>()) }
    // A refreshed inventory can bring a package back while this dialog is open.
    val selected = checked intersect names
    val enabled = !saving && !loading && error == null
    val dismiss = { if (!saving) onClose(0) }

    fun submit() {
        if (!enabled || selected.isEmpty() || !checkWrite()) return
        saving = true
        failed = false
        scope.launch {
            val result = CanonicalConfigRepository.commit(forgetAppSettings(selected, context.packageName))
            saving = false
            if (result.succeeded || result.operation?.settingsConfirmed == true) onClose(selected.size) else failed = true
        }
    }
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.settings_unavailable_configured_title)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (failed) Text(stringResource(R.string.settings_unavailable_configured_failed), color = MaterialTheme.colorScheme.error)
                LazyColumn(modifier = Modifier.heightIn(max = 440.dp)) {
                    item {
                        Text(stringResource(R.string.settings_unavailable_configured_body))
                        if (partial || error != null || loading) {
                            ProfileScanNotice(loading, !saving) { AppListCache.refresh(context) }
                        } else if (apps.isNotEmpty()) {
                            SelectUnavailableApps(selected.size, names.size, enabled) { checked = if (it) names else emptySet() }
                        }
                        if (apps.isEmpty() && !loading) Text(stringResource(R.string.settings_unavailable_configured_empty))
                    }
                    items(apps, key = { it.packageName }) { app ->
                        UnavailableAppRow(app, app.packageName in selected, enabled) {
                            checked = if (it) selected + app.packageName else selected - app.packageName
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = ::submit,
                enabled = enabled && selected.isNotEmpty(),
                colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error),
            ) {
                val label = if (selected.isEmpty()) R.string.settings_forget else R.string.settings_forget_count
                Text(stringResource(label, selected.size))
            }
        },
        dismissButton = { TextButton(onClick = dismiss, enabled = !saving) { Text(stringResource(R.string.btn_cancel)) } },
    )
}

@Composable
private fun ProfileScanNotice(
    loading: Boolean,
    enabled: Boolean,
    refresh: () -> Unit,
) {
    Column(
        modifier =
            Modifier
                .padding(
                    vertical = 8.dp,
                ).background(StatusColors.warningContainer(), MaterialTheme.shapes.medium)
                .padding(12.dp),
    ) {
        if (loading) {
            Text(stringResource(R.string.settings_unavailable_configured_loading))
        } else {
            Text(stringResource(R.string.settings_unavailable_configured_partial))
            TextButton(onClick = refresh, enabled = enabled) { Text(stringResource(R.string.action_refresh)) }
        }
    }
}

@Composable
private fun SelectUnavailableApps(
    count: Int,
    total: Int,
    enabled: Boolean,
    onSelect: (Boolean) -> Unit,
) {
    val state =
        when (count) {
            0 -> ToggleableState.Off
            total -> ToggleableState.On
            else -> ToggleableState.Indeterminate
        }
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .triStateToggleable(
                    state,
                    enabled,
                    Role.Checkbox,
                ) { onSelect(count != total) }
                .heightIn(min = 52.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        TriStateCheckbox(state, onClick = null, enabled = enabled)
        Text(stringResource(R.string.settings_forget_select_all), Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
        Text(stringResource(R.string.settings_forget_selected, count, total), style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun UnavailableAppRow(
    app: UnavailableConfiguredApp,
    checked: Boolean,
    enabled: Boolean,
    onChange: (Boolean) -> Unit,
) {
    val resources = LocalResources.current
    val roleText =
        app.roles.joinToString(", ") { role ->
            resources.getString(
                when (role) {
                    ConfiguredAppRole.Java -> R.string.chip_java_full
                    ConfiguredAppRole.Native -> R.string.chip_native_full
                    ConfiguredAppRole.AppHiding -> R.string.chip_app_hiding_full
                    ConfiguredAppRole.Ports -> R.string.chip_ports_full
                    ConfiguredAppRole.Hidden -> R.string.settings_role_hidden
                    ConfiguredAppRole.AutoHidden -> R.string.settings_role_auto_hidden
                },
            )
        }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    Row(
        modifier = Modifier.fillMaxWidth().toggleable(checked, enabled, Role.Checkbox, onValueChange = onChange).padding(vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Checkbox(checked, onCheckedChange = null, enabled = enabled)
        Column(modifier = Modifier.weight(1f)) {
            Text(app.packageName, style = MaterialTheme.typography.bodyMedium, fontFamily = FontFamily.Monospace)
            if (roleText.isNotEmpty()) Text(roleText, style = MaterialTheme.typography.bodySmall)
            if (app.excludedRoles.isNotEmpty()) {
                Text(
                    stringResource(R.string.rule_exception, app.excludedRoles.roleNames(resources)),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            if (app.excluded) {
                Text(
                    stringResource(R.string.settings_role_excluded),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}
