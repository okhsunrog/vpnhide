package dev.okhsunrog.vpnhide.settings

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import dev.okhsunrog.vpnhide.CanonicalConfigRepository
import dev.okhsunrog.vpnhide.CanonicalMutation
import dev.okhsunrog.vpnhide.CoreSessions
import dev.okhsunrog.vpnhide.LocalConfigWriteAccess
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.core.CoreRootEffect
import kotlinx.coroutines.launch
import uniffi.vpnhide_core_ffi.CoreBackendChoiceRequest
import uniffi.vpnhide_core_ffi.CoreBackendPreference
import uniffi.vpnhide_core_ffi.CoreMigrationKind
import uniffi.vpnhide_core_ffi.CoreZygiskChoiceWarning

/** Core supplies eligibility and upgrade deduplication; this only presents it. */
@Composable
internal fun BackendMigrationOffer() {
    val core by CoreSessions.updates.collectAsState()
    val status = core.state?.backendChoice ?: return
    val offer = status.migrationOffer ?: return
    if (!core.current || offer.kept) return
    var visible by remember(offer.sourceCommit) { mutableStateOf(!offer.displayed) }
    val scope = rememberCoroutineScope()
    val checkWrite = LocalConfigWriteAccess.current
    if (!visible) return
    LaunchedEffect(offer.sourceCommit) {
        submitBackendOfferEffect(CoreRootEffect.AcknowledgeBackendOffer(offer.sourceCommit, false))
    }
    val dismiss = {
        visible = false
        if (offer.kind == CoreMigrationKind.MANAGED_UPGRADE) {
            scope.launch { submitBackendOfferEffect(CoreRootEffect.AcknowledgeBackendOffer(offer.sourceCommit, true)) }
        }
        Unit
    }
    val choose: (CoreBackendPreference) -> Unit = { target ->
        if (checkWrite()) {
            visible = false
            val warning = CoreZygiskChoiceWarning.PROCESS_INJECTION_V1.takeIf { target == CoreBackendPreference.ZYGISK }
            scope.launch {
                submitBackendOfferEffect(
                    CoreRootEffect.StageBackendChoice(CoreBackendChoiceRequest(status.revision, target, warning)),
                )
            }
        }
    }
    val standalone = offer.kind != CoreMigrationKind.MANAGED_UPGRADE
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(if (standalone) R.string.standalone_migration_title else R.string.backend_migration_offer_title)) },
        text = {
            Text(
                when (offer.kind) {
                    CoreMigrationKind.MANAGED_UPGRADE -> {
                        stringResource(R.string.backend_migration_offer_body)
                    }

                    CoreMigrationKind.STANDALONE_CHOICE -> {
                        stringResource(
                            R.string.standalone_migration_choice,
                            backendChoiceLabel(offer.target),
                        )
                    }

                    CoreMigrationKind.ZYGISK_CONSENT -> {
                        stringResource(R.string.standalone_migration_zygisk)
                    }
                },
            )
        },
        confirmButton = {
            TextButton(onClick = { choose(offer.target) }) {
                Text(if (standalone) backendChoiceLabel(offer.target) else stringResource(R.string.backend_migration_offer_switch))
            }
        },
        dismissButton = {
            when (offer.kind) {
                CoreMigrationKind.MANAGED_UPGRADE -> {
                    TextButton(
                        onClick = dismiss,
                    ) { Text(stringResource(R.string.backend_migration_offer_keep)) }
                }

                CoreMigrationKind.STANDALONE_CHOICE -> {
                    TextButton(onClick = {
                        choose(CoreBackendPreference.ZYGISK)
                    }) { Text(stringResource(R.string.backend_migration_offer_keep)) }
                }

                CoreMigrationKind.ZYGISK_CONSENT -> {
                    TextButton(onClick = dismiss) { Text(stringResource(R.string.btn_cancel)) }
                }
            }
        },
    )
}

private suspend fun submitBackendOfferEffect(effect: CoreRootEffect) {
    CanonicalConfigRepository.commit(
        CanonicalMutation(emptyList(), coupledEffects = listOf(effect), protectAllDrafts = true),
    )
}
