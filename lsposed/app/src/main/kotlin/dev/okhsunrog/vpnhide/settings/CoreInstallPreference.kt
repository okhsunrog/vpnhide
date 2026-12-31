package dev.okhsunrog.vpnhide.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.SystemUpdate
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.ui.components.PreferenceRow

@Composable
private fun CoreInstallMethod.title() =
    stringResource(
        when (this) {
            CoreInstallMethod.ROOT_MANAGER -> R.string.core_method_manager
            CoreInstallMethod.DIRECT_ROOT -> R.string.core_method_direct
        },
    )

@Composable
internal fun CoreInstallPreference() {
    var open by rememberSaveable { mutableStateOf(false) }
    PreferenceRow(
        title = stringResource(R.string.core_method_title),
        subtitle = LocalSettingsState.current.coreInstallMethod.title(),
        icon = Icons.Default.SystemUpdate,
        index = 1,
        count = 2,
        onClick = { open = true },
    )
    if (open) CoreInstallMethodSheet { open = false }
}

@Composable
internal fun CoreInstallMethodButton(manager: String?) {
    var open by rememberSaveable { mutableStateOf(false) }
    val method = LocalSettingsState.current.coreInstallMethod
    TextButton(onClick = { open = true }) {
        Text(if (manager == null) method.title() else stringResource(R.string.core_method_with_manager, method.title(), manager))
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = stringResource(R.string.core_method_title))
    }
    if (open) CoreInstallMethodSheet { open = false }
}

/** Choosing the method is a local preference edit, even on the first-install screen. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun CoreInstallMethodSheet(dismiss: () -> Unit) {
    val selected = LocalSettingsState.current.coreInstallMethod
    val interactor = LocalSettingsInteractor.current
    val sheet =
        rememberBottomSheetState(
            initialValue = SheetValue.Hidden,
            enabledValues = setOf(SheetValue.Hidden, SheetValue.Expanded),
        )
    ModalBottomSheet(onDismissRequest = dismiss, sheetState = sheet) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .selectableGroup()
                .padding(bottom = 24.dp),
        ) {
            Text(
                stringResource(R.string.core_method_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.padding(horizontal = 24.dp, vertical = 12.dp),
            )
            CoreInstallMethod.entries.forEach { method ->
                Row(
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .selectable(
                                selected = selected == method,
                                role = Role.RadioButton,
                                onClick = {
                                    if (selected != method) interactor.setCoreInstallMethod(method)
                                    dismiss()
                                },
                            ).padding(horizontal = 24.dp, vertical = 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    RadioButton(selected = selected == method, onClick = null)
                    Column(Modifier.padding(start = 16.dp)) {
                        Text(method.title(), style = MaterialTheme.typography.titleMedium)
                        val detail =
                            when (method) {
                                CoreInstallMethod.ROOT_MANAGER -> R.string.core_method_manager_detail
                                CoreInstallMethod.DIRECT_ROOT -> R.string.core_method_direct_detail
                            }
                        Text(stringResource(detail), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}
