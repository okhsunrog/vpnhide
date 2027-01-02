package dev.okhsunrog.vpnhide.settings

import dev.okhsunrog.vpnhide.AutomaticRole
import dev.okhsunrog.vpnhide.CanonicalApp
import dev.okhsunrog.vpnhide.CanonicalConfig
import dev.okhsunrog.vpnhide.CanonicalEdit
import dev.okhsunrog.vpnhide.CanonicalMutation
import dev.okhsunrog.vpnhide.OperationSource

internal enum class ConfiguredAppRole {
    Java,
    Native,
    AppHiding,
    Ports,
    Hidden,
    AutoHidden,
}

internal data class UnavailableConfiguredApp(
    val packageName: String,
    val roles: List<ConfiguredAppRole>,
    val excluded: Boolean = false,
    val excludedRoles: Set<AutomaticRole> = emptySet(),
)

internal enum class PackageListSource {
    Java,
    Native,
    AppHiding,
    Ports,
    AllProtection,
}

internal enum class PackageListFormat {
    Comma,
    Lines,
}

internal fun unavailableConfiguredApps(
    config: CanonicalConfig,
    visiblePackages: Set<String>,
    selfPkg: String,
): List<UnavailableConfiguredApp> {
    val automatic = config.settings.autoHiddenPackages
    val excluded = config.settings.autoHideExcludedPackages
    val roleExceptions = config.settings.russianApps.excluded
    return (config.apps.keys + automatic + excluded + roleExceptions.keys)
        .asSequence()
        .filter { it != selfPkg && it !in visiblePackages }
        .sorted()
        .mapNotNull { pkg ->
            val roles = configuredAppRoles(config.apps[pkg] ?: CanonicalApp(), pkg in automatic)
            val skipped = roleExceptions[pkg].orEmpty()
            if (roles.isEmpty() && pkg !in excluded &&
                skipped.isEmpty()
            ) {
                null
            } else {
                UnavailableConfiguredApp(pkg, roles, pkg in excluded, skipped)
            }
        }.toList()
}

/** A single Save from the dialog and the agent bridge. Only explicit removal
 * forgets auto-hide exclusions. The shared Rust reducer owns that operation. */
internal fun forgetAppSettings(
    packages: Set<String>,
    selfPkg: String,
    source: OperationSource = OperationSource.Ui,
): CanonicalMutation = CanonicalMutation((packages - selfPkg).map { CanonicalEdit.RemoveApp(it) }, source)

internal fun packageListExportPackages(
    config: CanonicalConfig,
    source: PackageListSource,
    selfPkg: String,
): List<String> =
    config.apps
        .filter { (pkg, app) -> pkg != selfPkg && app.matchesPackageListSource(source) }
        .keys
        .sorted()

internal fun formatPackageListExport(
    config: CanonicalConfig,
    source: PackageListSource,
    format: PackageListFormat,
    selfPkg: String,
): String {
    val packages = packageListExportPackages(config, source, selfPkg)
    val separator =
        when (format) {
            PackageListFormat.Comma -> ","
            PackageListFormat.Lines -> "\n"
        }
    return packages.joinToString(separator)
}

internal fun packageListExportFileName(source: PackageListSource): String = "vpnhide_${source.name.lowercase()}_packages.txt"

private fun configuredAppRoles(
    app: CanonicalApp,
    automatic: Boolean,
): List<ConfiguredAppRole> =
    buildList {
        if (app.java) add(ConfiguredAppRole.Java)
        if (app.native.enabled) add(ConfiguredAppRole.Native)
        if (app.appHiding) add(ConfiguredAppRole.AppHiding)
        if (app.ports) add(ConfiguredAppRole.Ports)
        if (automatic) {
            add(ConfiguredAppRole.AutoHidden)
        } else if (app.hidden) {
            add(ConfiguredAppRole.Hidden)
        }
    }

private fun CanonicalApp.matchesPackageListSource(source: PackageListSource): Boolean =
    when (source) {
        PackageListSource.Java -> java
        PackageListSource.Native -> native.enabled
        PackageListSource.AppHiding -> appHiding
        PackageListSource.Ports -> ports
        PackageListSource.AllProtection -> java || native.enabled || appHiding || ports
    }
