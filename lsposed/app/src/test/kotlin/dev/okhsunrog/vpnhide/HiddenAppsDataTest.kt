package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.picker.AppAutoHideSignal
import dev.okhsunrog.vpnhide.picker.AppListSnapshot
import dev.okhsunrog.vpnhide.picker.AppSummary
import dev.okhsunrog.vpnhide.picker.AutoHideScan
import dev.okhsunrog.vpnhide.picker.applyAutoHiddenPackages
import dev.okhsunrog.vpnhide.picker.parsePackageInventory
import dev.okhsunrog.vpnhide.settings.AutoHideReason
import dev.okhsunrog.vpnhide.settings.HiddenAppState
import dev.okhsunrog.vpnhide.settings.HiddenAppsFilter
import dev.okhsunrog.vpnhide.settings.hiddenAppStates
import dev.okhsunrog.vpnhide.settings.updateHiddenAppsConfig
import dev.okhsunrog.vpnhide.settings.visibleHiddenAppStates
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HiddenAppsDataTest {
    private val self = "dev.okhsunrog.vpnhide"

    @Test
    fun `a partial inventory preserves missing automatic entries on refresh and unrelated edits`() {
        val missing = "com.other.profile"
        val other = "com.visible"
        val saved =
            CanonicalConfig(
                apps = mapOf(missing to CanonicalApp(hidden = true)),
                settings = CanonicalSettings(autoHiddenPackages = setOf(missing)),
            )
        val owner = "__VPNHIDE_PM_USER_BEGIN__:0\npackage:$other uid:10456\n__VPNHIDE_PM_USER_END__:0:0"
        val failed = "__VPNHIDE_PM_USER_BEGIN__:150\n__VPNHIDE_PM_USER_END__:150:7"
        val users = "__VPNHIDE_PM_USERS_STATUS__:plain:0\nUserInfo{0:Owner:c13}\nUserInfo{150:Work:1030}"
        val visible = AppSummary(other, other, null, isSystem = false)
        for (inventory in listOf(parsePackageInventory("$owner\n$failed", users), parsePackageInventory(owner, ""))) {
            assertTrue(inventory.partial)
            val snapshot = AppListSnapshot(listOf(visible), emptyMap(), null, 1, inventory.partial)
            val scan = snapshot.autoHide
            val scope = setOf(other, missing)
            val refreshed = applyAutoHiddenPackages(saved, self, scan)
            assertTrue(refreshed.apps.getValue(missing).hidden)
            val manual = updateHiddenAppsConfig(refreshed, self, scope, setOf(other), emptySet(), scan)
            val result = applyAutoHiddenPackages(manual, self, scan)
            assertEquals(setOf(missing), result.settings.autoHiddenPackages)
            assertTrue(result.apps.getValue(other).hidden)
            assertTrue(result.apps.getValue(missing).hidden)
            val excluded = updateHiddenAppsConfig(result, self, scope, setOf(other), setOf(missing), scan)
            assertFalse(excluded.apps.containsKey(missing))
            assertEquals(setOf(missing), excluded.settings.autoHideExcludedPackages)
            val complete = applyAutoHiddenPackages(result, self, scan.copy(partial = false))
            assertFalse(complete.apps.containsKey(missing))
            assertTrue(complete.apps.getValue(other).hidden)
        }
    }

    @Test
    fun `unchecking an uninstalled manual package stays visible and can be undone before saving`() {
        val pkg = "com.removed.client"
        val unseen = "com.other.profile"
        val config =
            CanonicalConfig(
                apps = mapOf(pkg to CanonicalApp(hidden = true, java = true), unseen to CanonicalApp(hidden = true)),
            )
        val saved = hiddenAppStates(config, self, emptyList())
        val cleared = updateHiddenAppsConfig(config, self, setOf(pkg), emptySet(), emptySet(), AutoHideScan(emptyList(), partial = false))
        val visible =
            visibleHiddenAppStates(saved, hiddenAppStates(cleared, self, emptyList()), HiddenAppsFilter.Manual, "removed", emptyMap())
        assertTrue(visible.single().unavailable)
        assertFalse(visible.single().hidden)
        assertFalse(visible.single().manual)
        assertTrue(cleared.apps.getValue(pkg).java)
        assertTrue(cleared.apps.getValue(unseen).hidden)
        val restored = updateHiddenAppsConfig(cleared, self, setOf(pkg), setOf(pkg), emptySet(), AutoHideScan(emptyList(), partial = false))
        assertTrue(hiddenAppStates(restored, self, emptyList()).single { it.packageName == pkg }.manual)
    }

    @Test
    fun `auto hide exclusion prevents an auto matched package from being hidden`() {
        val config =
            CanonicalConfig(
                settings =
                    CanonicalSettings(
                        autoHideExcludedPackages = setOf("com.vpn.client"),
                    ),
            )

        val updated =
            applyAutoHiddenPackages(
                config = config,
                selfPkg = self,
                scan = AutoHideScan(listOf(AppAutoHideSignal("com.vpn.client", declaresVpnService = true)), partial = false),
            )

        assertFalse(updated.apps.containsKey("com.vpn.client"))
        assertEquals(emptySet<String>(), updated.settings.autoHiddenPackages)
        assertEquals(setOf("com.vpn.client"), updated.settings.autoHideExcludedPackages)
    }

    @Test
    fun `hidden app states expose automatic manual and excluded sources`() {
        val config =
            CanonicalConfig(
                apps =
                    mapOf(
                        "com.manual" to CanonicalApp(hidden = true),
                        "com.auto" to CanonicalApp(hidden = true),
                    ),
                settings =
                    CanonicalSettings(
                        autoHideExcludedPackages = setOf("com.excluded"),
                        autoHiddenPackages = setOf("com.auto"),
                    ),
            )

        val states =
            hiddenAppStates(
                config = config,
                selfPkg = self,
                signals =
                    listOf(
                        AppAutoHideSignal("com.auto", declaresVpnService = true),
                        AppAutoHideSignal("com.excluded", declaresVpnService = true),
                    ),
            ).associateBy { it.packageName }

        assertTrue(states.getValue("com.manual").manual)
        assertFalse(states.getValue("com.manual").automatic)
        assertTrue(states.getValue("com.auto").automatic)
        assertEquals(listOf(AutoHideReason.VpnService), states.getValue("com.auto").reasons)
        assertTrue(states.getValue("com.excluded").excluded)
        assertFalse(states.getValue("com.excluded").hidden)
        assertEquals(listOf(AutoHideReason.VpnService), states.getValue("com.excluded").reasons)
    }

    @Test
    fun `hidden app states include ordinary visible apps for manual selection`() {
        val states =
            hiddenAppStates(
                config = CanonicalConfig(),
                selfPkg = self,
                signals = listOf(AppAutoHideSignal("com.normal")),
            )

        assertEquals(listOf("com.normal"), states.map { it.packageName })
        assertFalse(states.single().hidden)
        assertFalse(states.single().manual)
        assertFalse(states.single().automatic)
    }

    @Test
    fun `update hidden apps config saves exclusions and keeps manual choices`() {
        val config =
            CanonicalConfig(
                apps = mapOf("com.old.manual" to CanonicalApp(hidden = true)),
            )

        val updated =
            updateHiddenAppsConfig(
                config = config,
                selfPkg = self,
                visiblePackages = setOf("com.old.manual", "com.new.manual", "com.vpn"),
                selectedManualHiddenPackages = setOf("com.new.manual"),
                excludedPackages = setOf("com.vpn"),
                scan = AutoHideScan(listOf(AppAutoHideSignal("com.vpn", declaresVpnService = true)), partial = false),
            )

        assertFalse(updated.apps.containsKey("com.old.manual"))
        assertTrue(updated.apps.getValue("com.new.manual").hidden)
        assertFalse(updated.apps.containsKey("com.vpn"))
        assertEquals(setOf("com.vpn"), updated.settings.autoHideExcludedPackages)
    }

    @Test
    fun `visible hidden app states keep saved position while showing draft checkbox state`() {
        val saved =
            listOf(
                HiddenAppState(
                    packageName = "com.vpn",
                    manual = false,
                    automatic = true,
                    excluded = false,
                    reasons = listOf(AutoHideReason.VpnService),
                    unavailable = false,
                ),
                HiddenAppState(
                    packageName = "com.bank",
                    manual = false,
                    automatic = false,
                    excluded = false,
                    reasons = emptyList(),
                    unavailable = false,
                ),
            )
        val draft =
            listOf(
                saved[0].copy(automatic = false, excluded = true),
                saved[1],
            )

        val visible =
            visibleHiddenAppStates(
                savedStates = saved,
                draftStates = draft,
                filter = HiddenAppsFilter.Automatic,
                searchQuery = "",
                labelsByPackage = mapOf("com.vpn" to "VPN Client", "com.bank" to "Bank"),
            )

        assertEquals(listOf("com.vpn"), visible.map { it.packageName })
        assertFalse(visible.single().hidden)
        assertTrue(visible.single().excluded)
    }
}
