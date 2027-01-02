package dev.okhsunrog.vpnhide.diagnostics

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.okhsunrog.vpnhide.HelpArticle
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.StatusColors
import dev.okhsunrog.vpnhide.ui.components.EnhancedButton
import dev.okhsunrog.vpnhide.ui.components.EnhancedCard
import dev.okhsunrog.vpnhide.ui.components.GroupedCard
import dev.okhsunrog.vpnhide.ui.components.SectionHeader
import dev.okhsunrog.vpnhide.ui.theme.LocalDarkTheme
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckAssessment
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreControlFailure
import uniffi.vpnhide_core_ffi.CoreCoverageReason
import uniffi.vpnhide_core_ffi.CoreDiagnosticFailureKind
import uniffi.vpnhide_core_ffi.CoreDiagnosticStage
import uniffi.vpnhide_core_ffi.CoreFrameworkControlFailure
import uniffi.vpnhide_core_ffi.CoreFrameworkEvidencePhase
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import uniffi.vpnhide_core_ffi.CoreUnverifiedReason

@Composable
internal fun AutonomousDiagnosticStatusCard(
    snapshot: AutonomousDiagnosticSnapshot,
    onOpenHelp: (String) -> Unit,
    onRetry: () -> Unit,
) {
    val retry by DiagnosticsCache.retryState.collectAsStateWithLifecycle()
    val summary = snapshot.summary()
    val assessment = snapshot.assessment
    val missing = assessment?.missingComponents().orEmpty()
    val running = snapshot.current && assessment?.phase == CoreAssessmentPhase.RUNNING
    val color =
        when (summary) {
            CheckSummary.Leak -> StatusColors.errorContainer()
            CheckSummary.Passed -> if (missing.isEmpty()) StatusColors.successContainer() else StatusColors.warningContainer()
            CheckSummary.Interrupted, CheckSummary.Incomplete, CheckSummary.PendingPaths -> StatusColors.warningContainer()
            else -> StatusColors.neutralContainer()
        }
    EnhancedCard(modifier = Modifier.fillMaxWidth(), color = color) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val counts = assessment?.tally()
            val title =
                if (summary == CheckSummary.Passed && counts != null) {
                    stringResource(summary.title, counts.proven, counts.total)
                } else {
                    stringResource(summary.title)
                }
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            if (counts != null && !running && summary != CheckSummary.Passed) {
                Text(stringResource(R.string.autonomous_tally, counts.proven, counts.leaked, counts.unverified))
            }
            assessment?.failure?.let {
                Text(interruptionReason(it.stage, it.kind), style = MaterialTheme.typography.bodyMedium)
            }
            if (assessment?.cleanupConfirmed == false && assessment.failure?.kind != CoreDiagnosticFailureKind.CLEANUP_UNCONFIRMED) {
                Text(stringResource(R.string.autonomous_cleanup_unknown), style = MaterialTheme.typography.bodyMedium)
            }
            if (summary == CheckSummary.Passed && missing.isNotEmpty()) {
                for (reason in missing) Text(coverageReason(reason), style = MaterialTheme.typography.bodyMedium)
            } else {
                val hint =
                    when (snapshot.availability) {
                        AutonomousAvailability.ProtocolSkew -> R.string.core_version_mismatch_message
                        AutonomousAvailability.Offline -> R.string.check_unavailable_explanation
                        else -> summary.explanation
                    }
                Text(stringResource(hint), style = MaterialTheme.typography.bodyMedium)
            }
            if (retry.failure != null && retry.sourceSequence == snapshot.sources.core.sequence) {
                Text(stringResource(R.string.autonomous_retry_rejected), style = MaterialTheme.typography.bodySmall)
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                EnhancedButton(onClick = onRetry, enabled = !running && !retry.pending) {
                    Text(stringResource(R.string.retry))
                }
                TextButton(onClick = { onOpenHelp(HelpArticle.CHECK_RESULT_MEANINGS) }) {
                    Text(stringResource(R.string.check_results_help))
                }
            }
        }
    }
}

@Composable
internal fun AutonomousDiagnosticRows(
    snapshot: AutonomousDiagnosticSnapshot,
    onOpenHelp: (String) -> Unit,
) {
    val assessment = snapshot.assessment ?: return
    // Keep only the identity so an open dialog follows the same publication as the row.
    var selected by rememberSaveable { mutableStateOf<CoreRequiredCheck?>(null) }
    val visible = assessment.visibleChecks()
    val groups = visible.groupBy { it.exclusion }
    val padding = Modifier.padding(vertical = 10.dp, horizontal = 4.dp)
    groups[null]?.let { included ->
        SectionHeader(stringResource(R.string.check_included), modifier = padding)
        CheckGroup(included, snapshot) { selected = it }
    }
    if (groups.keys.any { it != null }) {
        SectionHeader(stringResource(R.string.check_excluded), modifier = padding)
        for ((reason, rows) in groups) {
            if (reason == null) continue
            Text(coverageReason(reason), modifier = padding, style = MaterialTheme.typography.bodyMedium)
            CheckGroup(rows, snapshot) { selected = it }
        }
    }
    visible.firstOrNull { it.check == selected }?.let { row ->
        CheckDialog(row, snapshot, onDismiss = { selected = null }, onOpenHelp = onOpenHelp)
    }
}

@Composable
private fun CheckGroup(
    rows: List<CoreCheckAssessment>,
    snapshot: AutonomousDiagnosticSnapshot,
    onSelect: (CoreRequiredCheck) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        rows.forEachIndexed { index, row ->
            val status = row.displayStatus(snapshot.current && snapshot.assessment?.phase == CoreAssessmentPhase.RUNNING)
            val note =
                if (row.exclusion == null) {
                    rowNotes(row, status, snapshot).firstOrNull()
                        ?: if (status == CheckStatus.System) stringResource(R.string.check_system_note) else null
                } else {
                    null
                }
            GroupedCard(index, rows.size, modifier = Modifier.fillMaxWidth(), onClick = { onSelect(row.check) }) {
                Row(
                    Modifier.heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(
                                stringResource(row.check.guide().title),
                                modifier = Modifier.padding(end = 8.dp),
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.SemiBold,
                            )
                            CheckLabel(status, snapshot.current)
                        }
                        note?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Icon(
                        Icons.AutoMirrored.Filled.KeyboardArrowRight,
                        contentDescription = null,
                        modifier = Modifier.padding(start = 4.dp).size(18.dp),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun CheckLabel(
    status: CheckStatus,
    current: Boolean,
) {
    val tone =
        when (status) {
            CheckStatus.Hidden, CheckStatus.System -> if (LocalDarkTheme.current) StatusColors.successDot else StatusColors.successBadge
            CheckStatus.Leak -> StatusColors.errorHeader()
            CheckStatus.Unverified -> StatusColors.warningHeader()
            CheckStatus.Pending -> MaterialTheme.colorScheme.primary
            else -> StatusColors.neutralHeader()
        }
    Text(
        stringResource(status.title),
        style = MaterialTheme.typography.labelLarge,
        color = if (current) tone else StatusColors.neutralHeader(),
    )
}

@Composable
private fun CheckDialog(
    row: CoreCheckAssessment,
    snapshot: AutonomousDiagnosticSnapshot,
    onDismiss: () -> Unit,
    onOpenHelp: (String) -> Unit,
) {
    val guide = row.check.guide()
    val status = row.displayStatus(snapshot.current && snapshot.assessment?.phase == CoreAssessmentPhase.RUNNING)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(guide.title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (!snapshot.current) Text(stringResource(R.string.check_history_explanation))
                CheckLabel(status, snapshot.current)
                Text(stringResource(guide.purpose))
                for (note in rowNotes(row, status, snapshot)) Text(note)
                if (status == CheckStatus.Leak && snapshot.summary() == CheckSummary.PendingPaths) {
                    Text(stringResource(R.string.dashboard_issue_filesystem_hiding_pending_enable))
                } else {
                    Text(stringResource(status.explanation))
                }
            }
        },
        dismissButton = {
            TextButton(onClick = {
                onDismiss()
                onOpenHelp(row.helpArticle())
            }) { Text(stringResource(R.string.check_open_help)) }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.config_close)) } },
    )
}

@Composable
private fun rowNotes(
    row: CoreCheckAssessment,
    status: CheckStatus,
    snapshot: AutonomousDiagnosticSnapshot,
): List<String> =
    buildList {
        if (row.check == CoreRequiredCheck.IOCTL_ADDRESSES && snapshot.addressSizeMismatch) {
            add(stringResource(R.string.autonomous_ifconf_size_mismatch))
        }
        val outcome = row.outcome
        if (outcome is CoreCheckOutcome.Unverified) addAll(diagnosticReasons(outcome.reason))
        if (row.androidAccessDenied && status != CheckStatus.System) {
            add(stringResource(if (status == CheckStatus.Leak) R.string.check_partial_denial else R.string.autonomous_blocked_by_android))
        }
        for (reason in row.coverageNotes()) add(coverageReason(reason))
    }.distinct()

@Composable
private fun coverageReason(reason: CoreCoverageReason): String =
    when (reason) {
        CoreCoverageReason.NativeBackendAbsent -> {
            stringResource(R.string.autonomous_no_native)
        }

        CoreCoverageReason.FrameworkAbsent -> {
            stringResource(R.string.autonomous_no_framework)
        }

        CoreCoverageReason.FrameworkDisabled -> {
            stringResource(R.string.autonomous_framework_disabled)
        }

        CoreCoverageReason.FeatureDisabled -> {
            stringResource(R.string.autonomous_feature_disabled)
        }

        CoreCoverageReason.DirectSyscallBypassesZygisk -> {
            stringResource(R.string.autonomous_syscall_outside)
        }

        is CoreCoverageReason.AndroidApiBelow -> {
            stringResource(
                R.string.autonomous_api_minimum,
                reason.minimum.toInt(),
            )
        }
    }

@Composable
private fun diagnosticReasons(reason: CoreUnverifiedReason): List<String> =
    when (reason) {
        CoreUnverifiedReason.AwaitingEvidence -> {
            emptyList()
        }

        CoreUnverifiedReason.EvidenceUnavailable -> {
            listOf(stringResource(R.string.autonomous_reason_no_evidence))
        }

        CoreUnverifiedReason.AndroidAccessDenied -> {
            listOf(stringResource(R.string.autonomous_blocked_by_android))
        }

        is CoreUnverifiedReason.NativeControls -> {
            reason.controls.map { stringResource(nativeReasonLabel(it)) }.distinct()
        }

        is CoreUnverifiedReason.FrameworkControls -> {
            reason.failures
                .map {
                    val message = stringResource(frameworkReasonLabel(it.reason))
                    val phase = it.phase
                    if (phase ==
                        null
                    ) {
                        message
                    } else {
                        stringResource(R.string.autonomous_reason_in_phase, message, stringResource(phaseLabel(phase)))
                    }
                }.distinct()
        }

        is CoreUnverifiedReason.Interrupted -> {
            listOf(interruptionReason(reason.stage, reason.failure))
        }
    }

private fun nativeReasonLabel(reason: CoreControlFailure): Int =
    when (reason) {
        CoreControlFailure.INVALID_SPEC -> R.string.autonomous_reason_invalid

        CoreControlFailure.MISSING_POSITIVE_CONTROL -> R.string.autonomous_reason_missing_positive

        CoreControlFailure.MISSING_NEGATIVE_CONTROL -> R.string.autonomous_reason_missing_negative

        CoreControlFailure.FIXTURE_CHANGED, CoreControlFailure.ORDINARY_OBJECTS_CHANGED -> R.string.autonomous_reason_changed

        CoreControlFailure.PROBE_UNAVAILABLE -> R.string.autonomous_reason_probe_unavailable

        CoreControlFailure.CLEANUP_UNCONFIRMED -> R.string.autonomous_cleanup_unknown

        CoreControlFailure.NETLINK_LINK_REQUEST_DENIED,
        CoreControlFailure.PROC_ROUTE_REQUEST_DENIED,
        CoreControlFailure.PROC_INTERFACE_REQUEST_DENIED,
        -> R.string.autonomous_blocked_by_android
    }

private fun frameworkReasonLabel(reason: CoreFrameworkControlFailure): Int =
    when (reason) {
        CoreFrameworkControlFailure.INVALID_ENVELOPE -> R.string.autonomous_reason_invalid

        CoreFrameworkControlFailure.IDENTITY_CHANGED,
        CoreFrameworkControlFailure.SOURCE_CHANGED,
        CoreFrameworkControlFailure.ORDINARY_OBJECTS_CHANGED,
        -> R.string.autonomous_reason_changed

        CoreFrameworkControlFailure.MISSING_POSITIVE_CONTROL -> R.string.autonomous_reason_missing_positive

        CoreFrameworkControlFailure.MISSING_NEGATIVE_CONTROL -> R.string.autonomous_reason_missing_negative

        CoreFrameworkControlFailure.PRODUCTION_PATH_NOT_OBSERVED -> R.string.autonomous_reason_hook_not_observed

        CoreFrameworkControlFailure.MISSING_ROUTE_CONTROL -> R.string.autonomous_reason_route_control

        CoreFrameworkControlFailure.MISSING_CAPABILITY_CONTROL -> R.string.autonomous_reason_capability_control

        CoreFrameworkControlFailure.MISSING_TRANSPORT_INFO_CONTROL -> R.string.autonomous_reason_transport_info

        CoreFrameworkControlFailure.NETWORK_FOR_TYPE_UNAVAILABLE -> R.string.autonomous_reason_network_for_type

        CoreFrameworkControlFailure.ACTIVE_NETWORK_MISMATCH -> R.string.autonomous_reason_active_network_mismatch

        CoreFrameworkControlFailure.CALLBACK_MISMATCH -> R.string.autonomous_reason_callback_mismatch

        CoreFrameworkControlFailure.PROBE_UNAVAILABLE -> R.string.autonomous_reason_probe_unavailable

        CoreFrameworkControlFailure.CLEANUP_UNCONFIRMED -> R.string.autonomous_cleanup_unknown
    }

private fun phaseLabel(phase: CoreFrameworkEvidencePhase): Int =
    when (phase) {
        CoreFrameworkEvidencePhase.PREPARED -> R.string.autonomous_phase_prepared
        CoreFrameworkEvidencePhase.RAW -> R.string.autonomous_phase_raw
        CoreFrameworkEvidencePhase.PROTECTED -> R.string.autonomous_phase_protected
        CoreFrameworkEvidencePhase.REVOKED -> R.string.autonomous_phase_revoked
    }

private fun interruptionLabel(failure: CoreDiagnosticFailureKind): Int =
    when (failure) {
        CoreDiagnosticFailureKind.TIMEOUT -> R.string.autonomous_reason_timeout
        CoreDiagnosticFailureKind.BUSY -> R.string.autonomous_reason_busy
        CoreDiagnosticFailureKind.CANCELLED -> R.string.autonomous_reason_cancelled
        CoreDiagnosticFailureKind.UNAVAILABLE -> R.string.autonomous_reason_probe_unavailable
        CoreDiagnosticFailureKind.CLEANUP_UNCONFIRMED -> R.string.autonomous_cleanup_unknown
    }

@Composable
private fun interruptionReason(
    stage: CoreDiagnosticStage,
    kind: CoreDiagnosticFailureKind,
): String {
    val name =
        when (stage) {
            CoreDiagnosticStage.COORDINATOR -> R.string.check_stage_start
            CoreDiagnosticStage.NATIVE_FIXTURE -> R.string.check_stage_prepare
            CoreDiagnosticStage.WORKER_START -> R.string.check_stage_process
            CoreDiagnosticStage.NATIVE_MEASUREMENT -> R.string.check_stage_native
            CoreDiagnosticStage.FRAMEWORK_AND_PORTS -> R.string.check_stage_android
            CoreDiagnosticStage.CLEANUP -> R.string.check_stage_cleanup
        }
    return stringResource(R.string.autonomous_reason_in_phase, stringResource(name), stringResource(interruptionLabel(kind)))
}
