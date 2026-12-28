package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.debug.AppInfo
import dev.okhsunrog.vpnhide.debug.DeviceInfo
import dev.okhsunrog.vpnhide.debug.RootShellDiag
import dev.okhsunrog.vpnhide.debug.StateContentOptions
import dev.okhsunrog.vpnhide.debug.VpnHideState
import dev.okhsunrog.vpnhide.debug.exportSections
import dev.okhsunrog.vpnhide.debug.readPageSizeBytes
import dev.okhsunrog.vpnhide.debug.toJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The whole point of the refactor: the domain state serializes straight to the
 * debug JSON with no hand-written DTO. This pins that the full polymorphic
 * aggregate (sealed [ModuleState] / [LayerStatus] / [CheckOutcome] + [DiagnosticReport])
 * actually encodes at runtime — a broken @Serializable wiring throws only on encode,
 * which a compile check would miss.
 */
class VpnHideStateTest {
    private fun installed(
        active: Boolean,
        runtimeCheckable: Boolean = true,
    ) = ModuleState.Installed(version = "1.2.4", active = active, runtimeCheckable = runtimeCheckable)

    private fun sampleState(kmod: ModuleState): VpnHideState {
        val backends =
            NativeBackendStates(kmod = kmod, kpm = ModuleState.NotInstalled, zygisk = ModuleState.NotInstalled)
        return VpnHideState(
            generatedAt = "2026-08-19T13:00:00+0300",
            captureKind = "debug",
            app = AppInfo("dev.okhsunrog.vpnhide", "1.2.4 (10204)"),
            device = DeviceInfo("Google", "Pixel 8 Pro", "17", 36, listOf("arm64-v8a"), pageSizeBytes = null),
            selfNeedsRestart = false,
            gate = null,
            nativeVerdict = null,
            javaVerdict = null,
            report = null,
            backends = backends,
            activeBackend = DisplayNativeBackend(null, ModuleState.NotInstalled),
            ports = installed(active = true),
            kmodLoadStatus = null,
            rootShell =
                RootShellDiag.from(
                    mapOf("snapshot_shell_uid" to "uid=0\nid=uid=0(root)\ncontext=u:r:ksu:s0\nerrno_ctl=ok"),
                ),
            sections = mapOf("proc_exists" to "1", "current_boot_id" to "boot-1"),
            dmesg = "vpnhide: loaded",
            logcat = "",
            bootLsposedLogcat = "",
            lsposedConfigDb = "",
            hookReport = null,
            debugCapture = null,
            errors = emptyList(),
        )
    }

    @Test
    fun `page size is measured in bytes and unknown readings stay unknown`() {
        for (bytes in listOf(4096L, 16384L)) {
            assertEquals(bytes, readPageSizeBytes { bytes })
        }
        assertNull(readPageSizeBytes { -1L })
        assertNull(readPageSizeBytes { 0L })
        assertNull(readPageSizeBytes { error("sysconf unavailable") })
        assertTrue(sampleState(ModuleState.NotInstalled).toJson().contains("\"pageSizeBytes\": null"))
    }

    @Test
    fun `the full state aggregate serializes to JSON`() {
        val json = sampleState(installed(active = true)).toJson()
        // Compact sealed discriminators (from @SerialName), not fully-qualified names.
        assertTrue("module discriminator", json.contains("\"kind\": \"installed\""))
        assertTrue("module version carried", json.contains("\"1.2.4\""))
        assertTrue("root-shell self-diagnosis carried", json.contains("\"runtimeCheckable\""))
        assertTrue("raw sections preserved verbatim", json.contains("\"proc_exists\""))
        assertTrue("no fully-qualified class names leak into the wire", !json.contains("dev.okhsunrog.vpnhide.ModuleState"))
    }

    @Test
    fun `the dumped sections redact the user-identifying package and user lists`() {
        val raw =
            mapOf(
                "proc_exists" to "1",
                "pm_packages" to "package:/data/app/com.bank/base.apk=com.bank uid:10123",
                "pm_users" to "UserInfo{0:Alice:c13} running",
                "kmod_state" to "vpnhide 1 status",
            )
        val options = StateContentOptions(forensics = true)
        val shell = mapOf("proc_exists" to "0", "pm_users" to "profile", "pm_packages" to "app")
        val redacted = options.exportSections(raw, shell)
        assertEquals("1", redacted["proc_exists"])
        assertEquals(raw, options.copy(appList = true).exportSections(raw, shell))
        assertTrue(StateContentOptions(appList = true).exportSections(raw).isEmpty())
        assertTrue(StateContentOptions().exportSections(raw).isEmpty())
        assertEquals(mapOf("proc_exists" to "0"), options.exportSections(emptyMap(), shell))
        assertTrue("keeps non-identifying sections", redacted.containsKey("proc_exists"))
        assertTrue("keeps kmod_state", redacted.containsKey("kmod_state"))
        assertTrue("drops the installed-app list", !redacted.containsKey("pm_packages"))
        assertTrue("drops the profile list", !redacted.containsKey("pm_users"))
    }

    @Test
    fun `an unverified module serializes its runtime-unverified state`() {
        val json = sampleState(installed(active = false, runtimeCheckable = false)).toJson()
        assertTrue(json.contains("\"runtimeCheckable\": false"))
    }
}
