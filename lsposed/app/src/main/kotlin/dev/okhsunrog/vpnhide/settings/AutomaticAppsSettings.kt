package dev.okhsunrog.vpnhide.settings

import android.content.res.Resources
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.okhsunrog.vpnhide.AutomaticRole
import dev.okhsunrog.vpnhide.CanonicalConfigRepository
import dev.okhsunrog.vpnhide.CanonicalEdit
import dev.okhsunrog.vpnhide.CanonicalMutation
import dev.okhsunrog.vpnhide.LocalConfigWriteAccess
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.RussianAppRule
import dev.okhsunrog.vpnhide.ui.components.PreferenceRow
import kotlinx.coroutines.launch
import uniffi.vpnhide_core_ffi.CoreExistingApps

internal fun Set<AutomaticRole>.roleNames(resources: Resources): String =
    sorted().joinToString(", ") { role ->
        resources.getString(
            when (role) {
                AutomaticRole.Java -> R.string.chip_java_full
                AutomaticRole.Native -> R.string.chip_native_full
                AutomaticRole.AppHiding -> R.string.chip_app_hiding_full
                AutomaticRole.Ports -> R.string.chip_ports_full
            },
        )
    }

@Composable
internal fun AutomaticAppsPreference(rule: RussianAppRule?) {
    val checkWrite = LocalConfigWriteAccess.current
    var open by remember { mutableStateOf(false) }
    PreferenceRow(
        title = stringResource(R.string.rule_russian_apps),
        subtitle =
            when {
                rule == null -> stringResource(R.string.settings_loading)
                rule.roles.isEmpty() -> stringResource(R.string.rule_russian_disabled)
                else -> stringResource(R.string.rule_russian_enabled, rule.roles.roleNames(LocalResources.current))
            },
        icon = Icons.Default.Tune,
        index = 4,
        count = 5,
        enabled = rule != null,
        onClick = { if (checkWrite()) open = true },
    )
    if (open && rule != null) {
        AutomaticAppsDialog(rule.roles) { open = false }
    }
}

@Composable
private fun AutomaticAppsDialog(
    saved: Set<AutomaticRole>,
    close: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val resources = LocalResources.current
    val checkWrite = LocalConfigWriteAccess.current
    var roles by remember { mutableStateOf(saved) }
    var existing by remember { mutableStateOf<CoreExistingApps?>(null) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scroll = rememberScrollState()
    LaunchedEffect(error, scroll.maxValue) {
        if (error != null) scroll.scrollTo(scroll.maxValue)
    }
    val adding = (roles - saved).isNotEmpty()
    val canSave = !saving && roles != saved && (!adding || existing != null)
    val save = {
        if (canSave && checkWrite()) {
            saving = true
            val edit = CanonicalEdit.RussianApps(roles, existing ?: CoreExistingApps.KEEP)
            scope.launch {
                val result =
                    CanonicalConfigRepository.commit(
                        CanonicalMutation(listOf(edit), protectAllDrafts = adding),
                    )
                saving = false
                if (result.succeeded || result.operation?.settingsConfirmed == true) {
                    close()
                } else {
                    error =
                        result.nativeCapacity?.let { resources.getString(R.string.rule_native_limit, it.total, it.capacity) }
                            ?: resources.getString(R.string.rule_save_failed)
                }
            }
        }
    }
    AlertDialog(
        onDismissRequest = { if (!saving) close() },
        title = { Text(stringResource(R.string.rule_russian_apps)) },
        text = {
            Column(Modifier.verticalScroll(scroll)) {
                Text(stringResource(R.string.rule_russian_explanation))
                AutomaticRole.entries.forEach { role ->
                    val selected = role in roles
                    RoleOption(role, selected, !saving) {
                        roles = if (selected) roles - role else roles + role
                        error = null
                    }
                }
                if (adding) {
                    ExistingChoices(existing, !saving) {
                        existing = it
                        error = null
                    }
                }
                val message = error
                if (message == null) {
                    Text(stringResource(R.string.rule_manual_edits), style = MaterialTheme.typography.bodySmall)
                } else {
                    Text(message, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = { TextButton(enabled = canSave, onClick = save) { Text(stringResource(R.string.btn_save)) } },
        dismissButton = { TextButton(enabled = !saving, onClick = close) { Text(stringResource(R.string.btn_cancel)) } },
    )
}

@Composable
private fun RoleOption(
    role: AutomaticRole,
    checked: Boolean,
    enabled: Boolean,
    change: () -> Unit,
) {
    val label =
        when (role) {
            AutomaticRole.Java -> R.string.rule_java
            AutomaticRole.Native -> R.string.rule_native
            AutomaticRole.AppHiding -> R.string.rule_app_hiding
            AutomaticRole.Ports -> R.string.rule_ports
        }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, enabled, Role.Checkbox) { change() },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, onCheckedChange = null, enabled = enabled)
        Text(stringResource(label), Modifier.padding(start = 12.dp))
    }
}

@Composable
private fun ExistingChoices(
    selected: CoreExistingApps?,
    enabled: Boolean,
    choose: (CoreExistingApps) -> Unit,
) {
    Column(Modifier.selectableGroup()) {
        Text(stringResource(R.string.rule_scope), style = MaterialTheme.typography.titleSmall)
        CoreExistingApps.entries.forEach { option ->
            val checked = option == selected
            Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(checked, enabled, Role.RadioButton) { choose(option) },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(checked, onClick = null, enabled = enabled)
                Text(
                    stringResource(if (option == CoreExistingApps.KEEP) R.string.rule_only_new else R.string.rule_include_existing),
                    Modifier.padding(start = 12.dp),
                )
            }
        }
    }
}
