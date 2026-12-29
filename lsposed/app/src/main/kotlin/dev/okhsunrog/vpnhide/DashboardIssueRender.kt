package dev.okhsunrog.vpnhide

import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Resources

/**
 * Wording for a [DashboardIssue]. The decision of *whether* an issue exists is
 * [dashboardIssues]; everything here is presentation, which is why it is the
 * only half that needs a [Context].
 *
 * Split per issue group so each `when` stays small — one 28-branch dispatch
 * would be a complexity hotspot for no benefit.
 */
internal fun DashboardIssue.toMessage(
    context: Context,
    res: Resources,
): DashboardMessage =
    when (this) {
        is DashboardIssue.Lsposed -> lsposedMessage(context, res)
        is DashboardIssue.Module -> moduleMessage(res)
        is DashboardIssue.Target -> targetMessage(res)
        is DashboardIssue.Environment -> environmentMessage(res)
        is DashboardIssue.Protection -> protectionMessage(res)
    }

private fun err(
    text: String,
    downloadArtifact: String? = null,
    helpArticle: String? = null,
) = DashboardMessage(DashboardMessageSeverity.ERROR, text, downloadArtifact = downloadArtifact, helpArticle = helpArticle)

private fun warn(
    text: String,
    downloadArtifact: String? = null,
    helpArticle: String? = null,
) = DashboardMessage(DashboardMessageSeverity.WARNING, text, downloadArtifact = downloadArtifact, helpArticle = helpArticle)

private fun info(
    text: String,
    action: DashboardMessageAction? = null,
    helpArticle: String? = null,
) = DashboardMessage(DashboardMessageSeverity.INFO, text, action, helpArticle = helpArticle)

// Help article ids (see docs/help/manifest.json) an issue banner can link to,
// so "Learn more" lands on the section that explains and fixes that issue.
private object HelpArticle {
    const val CHOOSING_NATIVE = "choosing-native"
    const val KPM_INSTALL = "kpm-install"
    const val ZYGISK_INSTALL = "zygisk-install"
    const val FIRST_INSTALL = "first-install"
    const val MODULE_NOT_ACTIVE = "module-not-active"
    const val UPDATING = "updating"
    const val FIRST_SETUP = "first-setup"
    const val PORTS = "ports"
    const val EXPERIMENTAL_PROTECTION = "experimental-protection"
    const val WORK_PROFILES = "work-profiles"
    const val DETECTION_VECTORS = "detection-vectors"
    const val CHECK_RESULT_MEANINGS = "check-result-meanings"
    const val COLLECT_REPORT = "collect-report"
}

private fun DashboardIssue.Lsposed.lsposedMessage(
    context: Context,
    res: Resources,
): DashboardMessage =
    when (this) {
        DashboardIssue.LsposedNotInstalled -> {
            err(res.getString(R.string.dashboard_issue_lsposed_not_installed), helpArticle = HelpArticle.FIRST_INSTALL)
        }

        DashboardIssue.LsposedNeedsReboot -> {
            err(res.getString(R.string.dashboard_issue_reboot), helpArticle = HelpArticle.MODULE_NOT_ACTIVE)
        }

        DashboardIssue.LsposedConfigUnreadable -> {
            err(res.getString(R.string.dashboard_issue_lsposed_config_unreadable))
        }

        DashboardIssue.LsposedNotEnabled -> {
            err(res.getString(R.string.dashboard_issue_lsposed_not_enabled), helpArticle = HelpArticle.FIRST_INSTALL)
        }

        DashboardIssue.LsposedNoSystemScope -> {
            err(res.getString(R.string.dashboard_issue_lsposed_no_system_scope), helpArticle = HelpArticle.FIRST_INSTALL)
        }

        is DashboardIssue.LsposedExtraScope -> {
            // Extra entries work, they are only cosmetic noise — warn, don't error.
            warn(
                res.getString(
                    R.string.dashboard_issue_lsposed_extra_scope,
                    entries.joinToString(", ") { resolveScopeEntryLabel(context, it) },
                ),
            )
        }

        is DashboardIssue.LsposedFieldRename -> {
            err(res.getString(R.string.dashboard_issue_lsposed_field_rename, fields, sdkLabel))
        }

        is DashboardIssue.LsposedInstallFailures -> {
            err(res.getString(R.string.dashboard_issue_lsposed_install_failures, detail))
        }
    }

private fun DashboardIssue.Module.moduleMessage(res: Resources): DashboardMessage =
    when (this) {
        is DashboardIssue.CoreVersionMismatch -> {
            // A version gap is a warning: the modules keep working, the user just
            // needs to update the lagging side.
            warn(
                buildCoreVersionIssue(
                    res = res,
                    moduleVersion = moduleVersion,
                    appVersion = appVersion,
                ),
                downloadArtifact = downloadArtifact,
                helpArticle = HelpArticle.UPDATING,
            )
        }

        // Share the card diagnosis, but render its text with the current locale.
        is DashboardIssue.ModuleBroken -> {
            err(
                problem.renderText {
                    id,
                    args,
                    ->
                    res.getString(id, *args)
                },
                problem.downloadArtifact,
                helpArticle = HelpArticle.MODULE_NOT_ACTIVE,
            )
        }

        is DashboardIssue.ModuleNeedsReboot -> {
            warn(
                res.getString(R.string.dashboard_issue_module_reboot_to_activate, kind.displayName),
                helpArticle = HelpArticle.MODULE_NOT_ACTIVE,
            )
        }
    }

private fun DashboardIssue.Target.targetMessage(res: Resources): DashboardMessage =
    when (this) {
        DashboardIssue.NoTargets -> {
            info(res.getString(R.string.dashboard_issue_no_targets), helpArticle = HelpArticle.FIRST_SETUP)
        }

        is DashboardIssue.PortsRulesInactive -> {
            warn(
                if (failureDetail == null) {
                    res.getString(R.string.dashboard_issue_ports_rules_inactive)
                } else {
                    res.getString(R.string.dashboard_issue_ports_apply_failed, failureDetail)
                },
                helpArticle = HelpArticle.PORTS,
            )
        }
    }

private fun DashboardIssue.Environment.environmentMessage(res: Resources): DashboardMessage =
    when (this) {
        is DashboardIssue.FilesystemHidingPending -> {
            warn(
                res.getString(
                    if (enabling) {
                        R.string.dashboard_issue_filesystem_hiding_pending_enable
                    } else {
                        R.string.dashboard_issue_filesystem_hiding_pending_disable
                    },
                ),
                helpArticle = HelpArticle.EXPERIMENTAL_PROTECTION,
            )
        }

        DashboardIssue.FilesystemHidingSetupError -> {
            err(
                res.getString(R.string.dashboard_issue_filesystem_hiding_setup_error),
                helpArticle = HelpArticle.EXPERIMENTAL_PROTECTION,
            )
        }

        DashboardIssue.DebugLoggingOn -> {
            info(res.getString(R.string.dashboard_issue_debug_logging_on), helpArticle = HelpArticle.COLLECT_REPORT)
        }

        DashboardIssue.AgentBridgeOn -> {
            info(res.getString(R.string.dashboard_issue_agent_bridge_on))
        }

        DashboardIssue.SelinuxPermissive -> {
            warn(res.getString(R.string.dashboard_issue_selinux_permissive), helpArticle = HelpArticle.CHECK_RESULT_MEANINGS)
        }

        is DashboardIssue.InstalledInMultipleProfiles -> {
            warn(res.getString(R.string.dashboard_issue_self_multi_profile, profileCount), helpArticle = HelpArticle.WORK_PROFILES)
        }

        DashboardIssue.StandaloneMigrationRequired -> {
            err(res.getString(R.string.standalone_migration_required), helpArticle = HelpArticle.UPDATING)
        }

        DashboardIssue.ZygiskUnconfirmed -> {
            err(res.getString(R.string.dashboard_issue_zygisk_unconfirmed), helpArticle = HelpArticle.ZYGISK_INSTALL)
        }

        DashboardIssue.KpmInventoryUnavailable -> {
            err(res.getString(R.string.dashboard_issue_kpm_inventory), helpArticle = HelpArticle.KPM_INSTALL)
        }

        is DashboardIssue.ObsoleteModulesInstalled -> {
            err(
                res.getString(R.string.dashboard_issue_obsolete_modules, moduleIds.joinToString(", ")),
                helpArticle = HelpArticle.UPDATING,
            )
        }
    }

private fun DashboardIssue.Protection.protectionMessage(res: Resources): DashboardMessage =
    when (this) {
        DashboardIssue.ZygiskAppUnconfirmed -> {
            err(res.getString(R.string.dashboard_issue_zygisk_app), helpArticle = HelpArticle.ZYGISK_INSTALL)
        }

        DashboardIssue.ReZygisk515Android17 -> {
            err(res.getString(R.string.dashboard_issue_rezygisk_515), helpArticle = HelpArticle.ZYGISK_INSTALL)
        }

        DashboardIssue.ZygiskHooksFailed -> {
            err(res.getString(R.string.dashboard_issue_zygisk_hooks), helpArticle = HelpArticle.COLLECT_REPORT)
        }

        DashboardIssue.ZygiskLeak -> {
            err(res.getString(R.string.dashboard_issue_zygisk_leak), helpArticle = HelpArticle.COLLECT_REPORT)
        }

        is DashboardIssue.LsposedVersionMismatch -> {
            val text = res.getString(R.string.dashboard_issue_version_mismatch, runningVersion, appVersion)
            if (degraded) warn(text, helpArticle = HelpArticle.UPDATING) else info(text, helpArticle = HelpArticle.UPDATING)
        }
    }

/** Brand names, not localized — the same spellings the module cards use. */
private val FlashableModuleKind.displayName: String
    get() =
        when (this) {
            FlashableModuleKind.Kmod -> "kmod"
            FlashableModuleKind.Builtin -> "Built-in"
            FlashableModuleKind.Kpm -> "KPM"
            FlashableModuleKind.Zygisk -> "Zygisk"
            FlashableModuleKind.Core -> "Core"
        }

// Complexity is inherent: three per-kind string tables (older / newer / equal),
// one arm per flashable module in each. Adding the built-in backend nudged the
// branch count past the threshold, but the shape is flat dispatch, not tangled
// control flow.
@Suppress("CyclomaticComplexMethod")
private fun buildCoreVersionIssue(
    res: Resources,
    moduleVersion: String,
    appVersion: String,
): String =
    res.getString(
        when (compareSemver(normalizeVersion(moduleVersion), normalizeVersion(appVersion))) {
            null, 0 -> R.string.dashboard_issue_core_version_mismatch
            in Int.MIN_VALUE..-1 -> R.string.dashboard_issue_update_core
            else -> R.string.dashboard_issue_update_app_for_core
        },
        moduleVersion,
        appVersion,
    )

/**
 * An LSPosed scope entry (`pkg` or `pkg/user`) as the user would recognise it.
 * Falls back to the package name when the label is unavailable — a scope entry
 * can outlive the app it names.
 */
private fun resolveScopeEntryLabel(
    context: Context,
    entry: String,
): String {
    if (entry == "system" || entry == "system/0") return "System Framework"

    val packageName = entry.substringBefore('/')
    val userId = entry.substringAfter('/', "")
    return try {
        val appInfo = context.packageManager.getApplicationInfo(packageName, 0)
        val appLabel =
            context.packageManager
                .getApplicationLabel(appInfo)
                .toString()
                .trim()
        when {
            appLabel.isEmpty() -> packageName
            userId.isNotEmpty() && userId != "0" -> "$appLabel ($userId)"
            else -> appLabel
        }
    } catch (_: PackageManager.NameNotFoundException) {
        packageName
    }
}
