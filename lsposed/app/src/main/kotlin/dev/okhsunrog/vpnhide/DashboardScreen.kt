package dev.okhsunrog.vpnhide

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.HelpOutline
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Info
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.okhsunrog.vpnhide.maintenance.CoreInstallButton
import dev.okhsunrog.vpnhide.maintenance.CoreMaintenanceCard
import dev.okhsunrog.vpnhide.maintenance.CoreSource
import dev.okhsunrog.vpnhide.maintenance.coreSource
import dev.okhsunrog.vpnhide.migration.LegacyImportPrompt
import dev.okhsunrog.vpnhide.settings.LocalSettingsInteractor
import dev.okhsunrog.vpnhide.settings.LocalSettingsState
import dev.okhsunrog.vpnhide.ui.components.EnhancedButton
import dev.okhsunrog.vpnhide.ui.components.EnhancedCard
import dev.okhsunrog.vpnhide.ui.components.EnhancedOutlinedButton
import dev.okhsunrog.vpnhide.ui.theme.AppColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.vpnhide_core_ffi.AvailableUpdate
import uniffi.vpnhide_core_ffi.UpdateTarget
import uniffi.vpnhide_core_ffi.pairedCoreUpdate
import dev.okhsunrog.vpnhide.ui.components.SectionHeader as SharedSectionHeader

@Composable
fun DashboardScreen(
    selfNeedsRestart: Boolean,
    onOpenDiagnostics: () -> Unit,
    modifier: Modifier = Modifier,
    onOpenHelp: (String?) -> Unit = {},
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    val display by DashboardCache.presentation.collectAsStateWithLifecycle()
    val state = display.state
    val loadError by DashboardCache.error.collectAsStateWithLifecycle()
    val feed by UpdateCheckCache.release.collectAsStateWithLifecycle()
    val updatableCore = coreVersionForUpdate(display.core.runningVersion, state?.ports)
    val updateInfo =
        remember(feed, updatableCore) {
            feed?.offer(BuildConfig.VERSION_NAME, updatableCore)
                ?: updatableCore?.let { pairedCoreUpdate(BuildConfig.VERSION_NAME, it) }
        }
    var showContact by remember { mutableStateOf(false) }
    // Captured when the banner is tapped, not read live: a successful import
    // refreshes the dashboard (prompt → null) while the dialog is still showing
    // its result.
    var legacyImportDialog by remember { mutableStateOf<LegacyImportPrompt?>(null) }

    if (showContact) {
        ContactModal(onDismiss = { showContact = false })
    }
    legacyImportDialog?.let { prompt ->
        LegacyImportDialog(prompt = prompt, onDismiss = { legacyImportDialog = null })
    }

    // Both caches are reactive to tab switches without re-doing work:
    // ensureLoaded / ensureFresh are no-ops if the data is already
    // populated or an inflight job hasn't finished yet.
    LaunchedEffect(state == null && loadError == null, selfNeedsRestart) {
        if (state == null && loadError == null) {
            DashboardCache.ensureLoaded(context, selfNeedsRestart)
        }
        UpdateCheckCache.ensureFresh(scope)
    }

    Column(
        modifier =
            modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
    ) {
        Spacer(Modifier.height(12.dp))
        DashboardOverview(
            display = display,
            loadFailed = loadError != null,
            onOpenDiagnostics = onOpenDiagnostics,
        )
        Spacer(Modifier.height(12.dp))
        CoreMaintenanceCard()
        DashboardLink(Icons.Default.Info, R.string.dashboard_what_is_tested) { onOpenHelp("what-the-check-proves") }
        DashboardLink(Icons.AutoMirrored.Filled.HelpOutline, R.string.dashboard_setup_help) { onOpenHelp(null) }

        // Pinned status palette — shared by the Protection status banners
        // (NeedsRestart) and the Errors / Warnings issue banners below.
        // Theme.colorScheme.{errorContainer,tertiaryContainer} get remixed
        // by Material You to whatever the wallpaper suggests, which in
        // practice landed on "lavender" and "pink" on user devices — those
        // read as "note", not "problem". Same hardcoded pairs the module-
        // status cards use for active/inactive.
        val errorBg = StatusColors.errorContainer()
        val errorHeader = StatusColors.errorHeader()
        val warningBg = StatusColors.warningContainer()
        val warningHeader = StatusColors.warningHeader()
        val infoBg = StatusColors.neutralContainer()
        val infoHeader = StatusColors.neutralHeader()
        val onBannerColor = MaterialTheme.colorScheme.onSurface

        val error = loadError
        if (error != null) {
            DashboardLoadErrorCard(
                title = stringResource(R.string.dashboard_load_failed_title),
                message =
                    stringResource(
                        if (state == null) R.string.dashboard_load_failed_message else R.string.dashboard_refresh_failed_message,
                    ),
                containerColor = errorBg,
                titleColor = errorHeader,
                contentColor = onBannerColor,
                onRetry = { DashboardCache.refresh(context, selfNeedsRestart) },
            )
            Spacer(Modifier.height(12.dp))
        }
        if (state == null || !display.diagnostics.rootJoined) {
            if (error == null && state != null) {
                Text(stringResource(R.string.autonomous_metadata_pending))
                EnhancedButton(onClick = { DashboardCache.refresh(context, selfNeedsRestart) }) {
                    Text(stringResource(R.string.retry))
                }
            }
            return@Column
        }
        val errors = state.messages.filter { it.severity == DashboardMessageSeverity.ERROR }
        val warnings = state.messages.filter { it.severity == DashboardMessageSeverity.WARNING }
        // The empty selection is already covered by the overview. Keep its
        // stable reason in the bridge and in exported messages.
        val infos =
            state.messages.filter {
                it.severity == DashboardMessageSeverity.INFO && it.reason != DashboardIssue.NoTargets.toReason()
            }
        updateInfo?.let { info ->
            Spacer(Modifier.height(8.dp))
            UpdateAvailableCard(info)
        }

        // A pre-1.0 config is still on disk and this install already has roles,
        // so the startup importer left the call to the user.
        val legacyPrompt = state.legacyImport
        if (legacyPrompt != null && !LocalSettingsState.current.legacyImportDismissed) {
            val interactor = LocalSettingsInteractor.current
            Spacer(Modifier.height(8.dp))
            LegacyImportBanner(
                prompt = legacyPrompt,
                containerColor = infoBg,
                contentColor = onBannerColor,
                onImport = { legacyImportDialog = legacyPrompt },
                onHide = { interactor.setLegacyImportDismissed(true) },
            )
        }

        val onContact = { showContact = true }
        MessageSection(errors, R.string.dashboard_issues, errorHeader, errorBg, onBannerColor, onOpenDiagnostics, onContact, onOpenHelp)
        MessageSection(
            warnings,
            R.string.dashboard_warnings,
            warningHeader,
            warningBg,
            onBannerColor,
            onOpenDiagnostics,
            onContact,
            onOpenHelp,
        )
        MessageSection(infos, R.string.dashboard_info, infoHeader, infoBg, onBannerColor, onOpenDiagnostics, onContact, onOpenHelp)

        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun DashboardLink(
    icon: ImageVector,
    label: Int,
    onClick: () -> Unit,
) {
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    Surface(onClick = onClick, color = Color.Transparent, modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(12.dp))
            Text(
                text = stringResource(label),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.weight(1f),
            )
            Icon(
                Icons.AutoMirrored.Filled.KeyboardArrowRight,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

// ── UI Components ────────────────────────────────────────────────────────

// One severity block (issues / warnings / info): a counted section header over a
// list of StatusBanners. No-op when [messages] is empty, so the three call sites
// can't drift in spacing or action wiring. [titleRes] takes the count as its arg.
@Composable
internal fun MessageSection(
    messages: List<DashboardMessage>,
    titleRes: Int,
    headerColor: Color,
    containerColor: Color,
    contentColor: Color,
    onOpenDiagnostics: () -> Unit,
    onContact: () -> Unit,
    onOpenHelp: (String?) -> Unit,
) {
    if (messages.isEmpty()) return
    Spacer(Modifier.height(20.dp))
    SectionHeader(stringResource(titleRes, messages.size), color = headerColor)
    Spacer(Modifier.height(8.dp))
    for (message in messages) {
        StatusBanner(
            text = message.text,
            containerColor = containerColor,
            contentColor = contentColor,
            action = messageActionSlot(message, onOpenDiagnostics, onContact, onOpenHelp),
        )
        Spacer(Modifier.height(6.dp))
    }
}

// Maps a message's data-layer action tag to the actual button + handler in ONE
// place, so a new action is an enum case + one branch here — not an edit in
// every message loop. The data layer stays UI-free (it only emits the tag).
// Precedence: a concrete fix (download the zip) first, then a tagged action,
// then the contextual "Learn more" link into the guide.
private fun messageActionSlot(
    message: DashboardMessage,
    onOpenDiagnostics: () -> Unit,
    onContactAuthor: () -> Unit,
    onOpenHelp: (String?) -> Unit,
): (@Composable () -> Unit)? {
    if (message.downloadArtifact == CORE_PACKAGE_ARTIFACT) {
        coreRecoveryUrl(BuildConfig.VERSION_NAME, needsPair = false)?.let { url ->
            return { CoreDownloadButton(url, needsPair = false) }
        }
    }
    when (message.action) {
        DashboardMessageAction.ContactAuthor -> return ({ ContactAuthorButton(onClick = onContactAuthor) })
        DashboardMessageAction.OpenDiagnostics -> return ({ DetailsButton(onClick = onOpenDiagnostics) })
        null -> Unit
    }
    message.helpArticle?.let { article ->
        return { LearnMoreButton(onClick = { onOpenHelp(article) }) }
    }
    return null
}

@Composable
private fun DetailsButton(onClick: () -> Unit) {
    EnhancedOutlinedButton(onClick = onClick) {
        Text(stringResource(R.string.dashboard_action_details))
    }
}

@Composable
private fun LearnMoreButton(onClick: () -> Unit) {
    EnhancedOutlinedButton(onClick = onClick) {
        Text(stringResource(R.string.dashboard_action_learn_more))
    }
}

@Composable
internal fun DashboardLoadingState(modifier: Modifier = Modifier) {
    val animations = LocalSettingsState.current.animationsEnabled
    val alpha =
        if (animations) {
            val transition = rememberInfiniteTransition(label = "dashboardLoading")
            val pulseAlpha by
                transition.animateFloat(
                    initialValue = 0.42f,
                    targetValue = 0.88f,
                    animationSpec =
                        infiniteRepeatable(
                            animation = tween(durationMillis = 900),
                            repeatMode = RepeatMode.Reverse,
                        ),
                    label = "dashboardLoadingAlpha",
                )
            pulseAlpha
        } else {
            0.72f
        }

    Column(
        modifier =
            modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
    ) {
        Spacer(Modifier.height(12.dp))
        EnhancedCard(
            modifier = Modifier.fillMaxWidth(),
            shape = MaterialTheme.shapes.extraLarge,
            color = AppColors.cardContainer,
        ) {
            Column(modifier = Modifier.padding(18.dp).fillMaxWidth()) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    LoadingBlock(
                        modifier = Modifier.size(58.dp).clip(CircleShape),
                        alpha = alpha,
                    )
                    Spacer(Modifier.width(16.dp))
                    Column(Modifier.weight(1f)) {
                        LoadingBlock(
                            modifier = Modifier.fillMaxWidth(0.56f).height(24.dp),
                            alpha = alpha,
                        )
                        Spacer(Modifier.height(8.dp))
                        LoadingBlock(
                            modifier = Modifier.fillMaxWidth(0.82f).height(14.dp),
                            alpha = alpha,
                        )
                    }
                }
                Spacer(Modifier.height(18.dp))
                LoadingBlock(alpha = alpha, modifier = Modifier.fillMaxWidth().height(56.dp))
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    LoadingMetric(alpha = alpha, modifier = Modifier.weight(1f))
                    LoadingMetric(alpha = alpha, modifier = Modifier.weight(1f))
                }
            }
        }

        Spacer(Modifier.height(20.dp))
        LoadingSection(alpha = alpha, rows = 2)
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun LoadingMetric(
    alpha: Float,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier =
            modifier
                .clip(MaterialTheme.shapes.medium)
                .background(AppColors.cardContainerStrong)
                .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        LoadingBlock(
            modifier = Modifier.fillMaxWidth(0.68f).height(12.dp),
            alpha = alpha,
        )
        Spacer(Modifier.height(8.dp))
        LoadingBlock(
            modifier = Modifier.fillMaxWidth(0.42f).height(18.dp),
            alpha = alpha,
        )
    }
}

@Composable
private fun LoadingSection(
    alpha: Float,
    rows: Int,
) {
    LoadingBlock(
        modifier = Modifier.fillMaxWidth(0.42f).height(18.dp),
        alpha = alpha,
    )
    Spacer(Modifier.height(8.dp))
    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
        repeat(rows) { index ->
            LoadingRow(index = index, count = rows, alpha = alpha)
        }
    }
}

@Composable
private fun LoadingRow(
    index: Int,
    count: Int,
    alpha: Float,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(MaterialTheme.shapes.medium)
                .background(AppColors.cardContainer)
                .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        LoadingBlock(
            modifier = Modifier.size(40.dp),
            alpha = alpha,
        )
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            LoadingBlock(
                modifier = Modifier.fillMaxWidth(if (index == count - 1) 0.48f else 0.62f).height(16.dp),
                alpha = alpha,
            )
            Spacer(Modifier.height(8.dp))
            LoadingBlock(
                modifier = Modifier.fillMaxWidth(if (index == 0) 0.78f else 0.68f).height(12.dp),
                alpha = alpha,
            )
        }
    }
}

@Composable
private fun LoadingBlock(
    alpha: Float,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier =
            modifier
                .clip(MaterialTheme.shapes.medium)
                .alpha(alpha)
                .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.18f)),
    )
}

/**
 * Dashboard section title: the emphasized (titleMedium) variant, defaulting to
 * onSurface. Pass [color] for the colored issue/warning headers. Delegates to
 * the shared [SharedSectionHeader] so the rendering isn't duplicated per screen.
 */
@Composable
private fun SectionHeader(
    text: String,
    color: Color = MaterialTheme.colorScheme.onSurface,
) {
    SharedSectionHeader(text = text, color = color, emphasized = true)
}

@Composable
internal fun CoreDownloadButton(
    url: String,
    needsPair: Boolean,
    canInstall: Boolean = !needsPair,
) {
    if (canInstall && !needsPair) {
        CoreInstallButton(CoreSource.Paired(url))
        return
    }
    val uriHandler = LocalUriHandler.current
    EnhancedOutlinedButton(onClick = { val _ = runCatching { uriHandler.openUri(url) } }) {
        Text(
            if (needsPair) {
                stringResource(R.string.core_open_release)
            } else {
                stringResource(R.string.dashboard_install_recommendation_download, CORE_PACKAGE_ARTIFACT)
            },
        )
    }
}

@Composable
private fun DashboardLoadErrorCard(
    title: String,
    message: String,
    containerColor: Color,
    titleColor: Color,
    contentColor: Color,
    onRetry: () -> Unit,
) {
    EnhancedCard(
        modifier = Modifier.fillMaxWidth(),
        color = containerColor,
        shape = MaterialTheme.shapes.medium,
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.Bold,
                color = titleColor,
            )
            Spacer(Modifier.height(6.dp))
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = contentColor,
            )
            Spacer(Modifier.height(12.dp))
            EnhancedButton(onClick = onRetry) {
                Text(stringResource(R.string.retry))
            }
        }
    }
}

// ── Update & Changelog ──────────────────────────────────────────────────

@Composable
private fun UpdateAvailableCard(info: AvailableUpdate) {
    val context = LocalContext.current
    val source = info.coreSource()
    EnhancedCard(
        modifier = Modifier.fillMaxWidth(),
        color = StatusColors.infoContainer(),
    ) {
        Row(
            modifier = Modifier.padding(16.dp).fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(
                    text = stringResource(R.string.update_available_title),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.Bold,
                )
                Text(
                    text = context.updateDescription(info),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.7f),
                )
            }
            Spacer(Modifier.width(12.dp))
            if (source == null) {
                EnhancedButton(
                    onClick = {
                        val _ = runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(info.url))) }
                    },
                ) {
                    Text(stringResource(if (info.target == UpdateTarget.BOTH) R.string.update_open_release else R.string.update_download))
                }
            }
        }
        if (source != null) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 16.dp)) {
                CoreInstallButton(source)
            }
        }
    }
}

/** Compose the next startup prompt only after this one has been resolved. */
@Composable
internal fun StartupChangelog(content: @Composable () -> Unit) {
    val context = LocalContext.current
    val suppressed = LocalSettingsState.current.suppressChangelog
    var pending by remember { mutableStateOf(!suppressed && shouldShowChangelog(context)) }
    if (!pending) {
        content()
        return
    }
    var data by remember { mutableStateOf<ChangelogData?>(null) }
    LaunchedEffect(Unit) {
        val loaded = withContext(Dispatchers.IO) { loadChangelog(context) }
        if (loaded == null || loaded.history.isEmpty()) {
            pending = false
        } else {
            data = loaded
        }
        markChangelogSeen(context)
    }
    data?.let { ChangelogDialog(it) { pending = false } }
}

@Composable
private fun ChangelogDialog(
    data: ChangelogData,
    onDismiss: () -> Unit,
) {
    // Non-empty by construction — the caller only shows this dialog when
    // changelog history has entries (see the load effect above).
    val entries = remember(data) { data.history }
    var index by remember { mutableIntStateOf(0) }
    val entry = entries[index]
    val locale =
        LocalConfiguration.current.locales[0]
            .language
    val sectionLabels =
        mapOf(
            "added" to stringResource(R.string.changelog_section_added),
            "changed" to stringResource(R.string.changelog_section_changed),
            "fixed" to stringResource(R.string.changelog_section_fixed),
            "removed" to stringResource(R.string.changelog_section_removed),
            "deprecated" to stringResource(R.string.changelog_section_deprecated),
            "security" to stringResource(R.string.changelog_section_security),
            "notes" to stringResource(R.string.changelog_section_notes),
        )

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (entries.size > 1) {
                    IconButton(
                        onClick = { index-- },
                        enabled = index > 0,
                    ) {
                        Icon(
                            Icons.AutoMirrored.Filled.KeyboardArrowLeft,
                            contentDescription = null,
                        )
                    }
                }
                Text(
                    text = stringResource(R.string.changelog_title, entry.version),
                    modifier = Modifier.weight(1f),
                )
                if (entries.size > 1) {
                    IconButton(
                        onClick = { index++ },
                        enabled = index < entries.size - 1,
                    ) {
                        Icon(
                            Icons.AutoMirrored.Filled.KeyboardArrowRight,
                            contentDescription = null,
                        )
                    }
                }
            }
        },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                for (section in entry.sections) {
                    if (section.items.isEmpty()) continue
                    Text(
                        text = sectionLabels[section.type] ?: section.type,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.Bold,
                    )
                    for (item in section.items) {
                        val text = if (locale == "ru") item.ru else item.en
                        Text(
                            text = "\u2022 $text",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("OK")
            }
        },
    )
}
