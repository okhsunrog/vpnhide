package dev.okhsunrog.vpnhide

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.VerifiedUser
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.okhsunrog.vpnhide.diagnostics.guide
import dev.okhsunrog.vpnhide.diagnostics.tally
import dev.okhsunrog.vpnhide.ui.components.EnhancedCard
import dev.okhsunrog.vpnhide.ui.components.IconBubble
import dev.okhsunrog.vpnhide.ui.theme.AppColors
import dev.okhsunrog.vpnhide.ui.theme.LocalDarkTheme
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreBackendChoiceStage
import uniffi.vpnhide_core_ffi.CoreBackendPreference
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth

private enum class OverviewLayer { Java, Core }

@Composable
internal fun DashboardOverview(
    display: DashboardPresentation,
    loadFailed: Boolean,
    onOpenDiagnostics: () -> Unit,
) {
    val snapshot = display.diagnostics
    val state = display.state?.takeIf { snapshot.rootJoined && !loadFailed }
    val core = display.core
    val update = snapshot.sources.core
    val native = update.nativeStatusSnapshot()
    val current = native.model?.takeIf { native.current }
    val choice = update.state?.backendChoice?.takeIf { update.current }
    val measurement = snapshot.assessment?.takeIf { snapshot.current }
    val java = state?.lsposed
    val pathReboot = current?.filesystem?.showPathReboot(measurement) == true
    val headline =
        core.dashboardHeadline(
            measurement,
            java,
            current?.setup,
            noTargets = state?.messages?.any { it.reason == DashboardIssue.NoTargets.toReason() } == true,
            setupIssue = state?.messages?.any { it.severity == DashboardMessageSeverity.ERROR } == true,
            availability = snapshot.availability,
            pathReboot = pathReboot,
        )
    val heartbeat = snapshot.run?.zygisk?.takeIf { snapshot.current }
    val javaStatus =
        when (java) {
            is LsposedState.Active -> {
                measuredLayer(measurement?.frameworkVerdict, measurement?.phase)
            }

            is LsposedState.NeedsReboot -> {
                LayerDisplay(R.string.dashboard_reboot_needed)
            }

            is LsposedState.InstalledInactive -> {
                LayerDisplay(R.string.dashboard_installed_inactive)
            }

            LsposedState.NotInstalled -> {
                LayerDisplay(R.string.dashboard_not_installed)
            }

            null -> {
                LayerDisplay(
                    if (loadFailed) R.string.dashboard_protection_not_verified else R.string.dashboard_hero_checking_title,
                    LayerTone.Neutral,
                )
            }
        }
    val coreStatus =
        when {
            core.health == CoreHealth.Connecting && !loadFailed -> {
                LayerDisplay(coreHealthResource(core.health), LayerTone.Neutral)
            }

            core.health != CoreHealth.Ready -> {
                LayerDisplay(coreHealthResource(core.health))
            }

            pathReboot || choice?.stage == CoreBackendChoiceStage.PENDING_RESTART -> {
                LayerDisplay(R.string.backend_choice_pending)
            }

            current?.setup == CoreNativeSetupHealth.WAITING_FOR_PACKAGES -> {
                LayerDisplay(nativeSetupResource(current.setup), LayerTone.Neutral)
            }

            !current?.setup.readyForDashboard() -> {
                LayerDisplay(nativeSetupResource(current?.setup))
            }

            else -> {
                measuredLayer(
                    measurement?.nativeVerdict,
                    measurement?.phase,
                    choice?.desired == CoreBackendPreference.AUTO,
                    heartbeat?.status,
                )
            }
        }
    var detail by remember { mutableStateOf<OverviewLayer?>(null) }
    EnhancedCard(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.extraLarge) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            OverviewHeading(headline, measurement)
            ChecksRow(measurement, pathReboot, onOpenDiagnostics)
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                LayerTile(
                    R.string.dashboard_java,
                    R.string.dashboard_backend_lsposed,
                    javaStatus,
                    Modifier.weight(1f),
                ) { detail = OverviewLayer.Java }
                LayerTile(
                    R.string.dashboard_core,
                    current?.displayed?.backend?.let(::nativeBackendNameResource),
                    coreStatus,
                    Modifier.weight(1f),
                ) { detail = OverviewLayer.Core }
            }
            OverviewVersions(core.runningVersion)
        }
    }
    detail?.let { layer ->
        AlertDialog(
            onDismissRequest = { detail = null },
            title = { Text(if (layer == OverviewLayer.Java) stringResource(R.string.dashboard_java_backend) else "VPN Hide Core") },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (layer == OverviewLayer.Java) {
                        Text(
                            stringResource(
                                R.string.dashboard_backend_line,
                                stringResource(R.string.dashboard_backend_lsposed),
                                stringResource(if (java is LsposedState.Active) R.string.dashboard_active else javaStatus.label),
                            ),
                        )
                        Text("VPN Hide " + BuildConfig.VERSION_NAME)
                        (java as? LsposedState.Active)?.version?.let { Text(stringResource(R.string.dashboard_running_version, it)) }
                    } else {
                        Text(stringResource(coreHealthResource(core.health)))
                        core.detail?.let { Text(it) }
                        core.runningVersion?.let { Text(stringResource(R.string.dashboard_running_version, it)) }
                        core.installedVersion?.takeUnless { it == core.runningVersion }?.let {
                            Text(stringResource(R.string.dashboard_core_installed, it))
                        }
                        if (native.current) NativeCoreStatusCard(snapshot)
                        heartbeat?.let {
                            Text(stringResource(workerHookLabel(it.status)))
                            if (it.requestedHooks != null && it.installedHooks != null) {
                                Text(
                                    stringResource(
                                        R.string.dashboard_zygisk_masks,
                                        it.requestedHooks.toString(16),
                                        it.installedHooks.toString(16),
                                    ),
                                )
                            }
                        }
                        if (core.showPorts) {
                            Text(
                                stringResource(
                                    R.string.dashboard_core_ports,
                                    stringResource(R.string.dashboard_ports),
                                    core.portsTargets?.toString() ?: "—",
                                    stringResource(corePortsResource(core.ports)),
                                ),
                            )
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { detail = null }) { Text(stringResource(R.string.config_close)) } },
        )
    }
}

@Composable
private fun OverviewVersions(runningCore: String?) {
    val style = MaterialTheme.typography.bodySmall.copy(color = MaterialTheme.colorScheme.onSurfaceVariant)
    // Let long development versions wrap as separate labels so screenshots keep both commit IDs.
    FlowRow(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterHorizontally),
    ) {
        Text(stringResource(R.string.dashboard_apk_build, BuildConfig.VERSION_NAME), style = style)
        if (!runningCore.isNullOrBlank()) {
            Text(stringResource(R.string.dashboard_core_build, runningCore), style = style)
        }
    }
}

@Composable
private fun successText(): Color = if (LocalDarkTheme.current) StatusColors.successDot else StatusColors.successBadge

@Composable
private fun OverviewHeading(
    headline: DashboardHeadline,
    measurement: CoreDiagnosticAssessment?,
) {
    val ok = headline == DashboardHeadline.Hidden || headline == DashboardHeadline.Ready
    val busy =
        headline == DashboardHeadline.Running || headline == DashboardHeadline.Refreshing ||
            headline == DashboardHeadline.WaitingForApps
    val neutral = busy || headline == DashboardHeadline.AwaitingFirstCheck
    val (icon, tint, background) =
        when {
            ok -> Triple(Icons.Default.VerifiedUser, successText(), StatusColors.successContainer())
            neutral -> Triple(Icons.Default.Info, StatusColors.neutralHeader(), StatusColors.neutralContainer())
            headline == DashboardHeadline.Leaked -> Triple(Icons.Default.Warning, StatusColors.errorHeader(), StatusColors.errorContainer())
            else -> Triple(Icons.Default.Warning, StatusColors.warningHeader(), StatusColors.warningContainer())
        }
    val affected =
        when (headline) {
            DashboardHeadline.Leaked -> measurement?.checks?.singleOrNull { it.outcome == CoreCheckOutcome.Leaked }
            DashboardHeadline.Incomplete -> measurement?.checks?.singleOrNull { it.outcome is CoreCheckOutcome.Unverified }
            else -> null
        }
    Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        IconBubble(icon, tint, background, progress = busy)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(stringResource(headline.title), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
            Text(
                stringResource(affected?.check?.guide()?.title ?: headline.subtitle),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun ChecksRow(
    measurement: CoreDiagnosticAssessment?,
    pathReboot: Boolean,
    onClick: () -> Unit,
) {
    val tally = measurement?.tally()
    val score =
        when {
            measurement?.phase == CoreAssessmentPhase.RUNNING -> stringResource(R.string.dashboard_hero_checking_title)
            tally == null || tally.total == 0 -> stringResource(R.string.dashboard_protection_not_verified)
            else -> stringResource(R.string.dashboard_checks_count, tally.proven, tally.total)
        }
    val color =
        when {
            pathReboot -> StatusColors.warningHeader()
            measurement?.verdict == CoreDiagnosticVerdict.LEAKED -> StatusColors.errorHeader()
            measurement?.phase != CoreAssessmentPhase.FINISHED -> MaterialTheme.colorScheme.onSurfaceVariant
            measurement.verdict == CoreDiagnosticVerdict.PROVEN -> successText()
            else -> StatusColors.warningHeader()
        }
    Surface(onClick = onClick, color = AppColors.cardContainerStrong, shape = MaterialTheme.shapes.large) {
        Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.dashboard_checks), Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
            Text(score, style = MaterialTheme.typography.titleMedium, color = color, fontWeight = FontWeight.Bold)
            Chevron()
        }
    }
}

@Composable
private fun LayerTile(
    label: Int,
    name: Int?,
    status: LayerDisplay,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    val color =
        when (status.tone) {
            LayerTone.Success -> successText()
            LayerTone.Error -> StatusColors.errorHeader()
            LayerTone.Neutral -> MaterialTheme.colorScheme.onSurfaceVariant
            LayerTone.Warning -> StatusColors.warningHeader()
        }
    Surface(
        onClick = onClick,
        modifier = modifier.fillMaxHeight(),
        color = AppColors.cardContainerStrong,
        shape = MaterialTheme.shapes.large,
    ) {
        Column(Modifier.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(7.dp).background(color, CircleShape))
                Spacer(Modifier.width(6.dp))
                Text(
                    stringResource(label),
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Chevron()
            }
            Spacer(Modifier.height(6.dp))
            Text(
                name?.let { stringResource(it) } ?: "—",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                color = color,
            )
            Text(
                stringResource(status.label),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun Chevron() {
    Icon(
        Icons.AutoMirrored.Filled.KeyboardArrowRight,
        contentDescription = null,
        modifier = Modifier.size(20.dp),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}
