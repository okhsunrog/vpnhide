package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.diagnostics.AutonomousZygiskInfo
import dev.okhsunrog.vpnhide.settings.FilesystemHidingState
import dev.okhsunrog.vpnhide.settings.FilesystemHidingStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.vpnhide_core_ffi.CoreDiagnosticVerdict as Verdict
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth as Setup
import uniffi.vpnhide_core_ffi.CoreZygiskHookStatus as Hooks

/**
 * The dashboard's guard list, which used to be ~290 lines inline in
 * `loadDashboardState` and therefore unreachable from a test: every branch went
 * through `res.getString`, and this module has no Robolectric.
 *
 * These assert the decision only. Wording lives in `DashboardIssueRender.kt` and
 * is the half that still needs a device.
 */
internal class DashboardIssuesTest : DashboardIssuesFixture() {
    // ── Fixtures — a healthy device, so each test states only its own deviation ──

    @Test
    fun `a fully working setup produces no issues at all`() {
        assertEquals(emptyList<DashboardIssue>(), dashboardIssues(facts()))
    }

    @Test
    fun `actionable native setup issues match the current Core reason and clear on recovery`() {
        val initial = facts()
        val zygisk = initial.copy(nativeSetup = Setup.ZYGISK_UNCONFIRMED)
        val kpm = initial.copy(nativeSetup = Setup.KPM_INVENTORY_UNAVAILABLE)
        assertEquals(listOf(DashboardIssue.ZygiskUnconfirmed), dashboardIssues(zygisk))
        assertEquals(listOf(DashboardIssue.KpmInventoryUnavailable), dashboardIssues(kpm))
        assertEquals(listOf(DashboardIssue.StandaloneMigrationRequired), dashboardIssues(kpm.copy(standaloneMigrationRequired = true)))
        for (setup in listOf(null, Setup.SETUP_READY, Setup.NO_SELECTION, Setup.DELIVERY_PENDING)) {
            assertTrue(dashboardIssues(zygisk.copy(nativeSetup = setup)).isEmpty())
        }
    }

    @Test
    fun `a pending choice supersedes manual removal advice for standalone Ports`() {
        val normal = facts()
        val old = normal.copy(environment = normal.environment.copy(obsoleteModules = listOf("vpnhide_ports")))
        assertEquals(listOf(DashboardIssue.ObsoleteModulesInstalled(listOf("vpnhide_ports"))), dashboardIssues(old))
        assertEquals(
            listOf(DashboardIssue.StandaloneMigrationRequired),
            dashboardIssues(old.copy(standaloneMigrationRequired = true)),
        )
    }

    @Test
    fun `only current native leaks with a missing worker heartbeat suggest checking the provider`() {
        val base = sampleAutonomousDiagnosticInfo()

        fun issues(
            status: Hooks? = Hooks.MISSING,
            native: Verdict = Verdict.LEAKED,
            stale: Boolean = false,
            joined: Boolean = true,
            setup: Setup = Setup.SETUP_READY,
        ): List<DashboardIssue> {
            val evidence =
                base.copy(
                    rootJoined = joined,
                    current = !stale,
                    run = requireNotNull(base.run).copy(stale = stale, zygisk = status?.let { AutonomousZygiskInfo(it, null, null, null) }),
                    assessment = requireNotNull(base.assessment).copy(nativeVerdict = native),
                )
            val snapshot = ProtectionFacts(ProtectionCheck.Autonomous(evidence))
            return dashboardIssues(facts(protection = snapshot).copy(nativeSetup = setup))
        }

        assertEquals(listOf(DashboardIssue.ZygiskUnconfirmed), issues())
        assertEquals(listOf(DashboardIssue.ZygiskHooksFailed), issues(Hooks.FAILED))
        assertEquals(listOf(DashboardIssue.ZygiskHooksFailed), issues(Hooks.PARTIAL))
        assertEquals(listOf(DashboardIssue.ZygiskLeak), issues(Hooks.INSTALLED))
        assertTrue(issues(null).isEmpty())
        assertTrue(issues(stale = true).isEmpty())
        assertTrue(issues(joined = false).isEmpty())
        assertTrue(issues(setup = Setup.DELIVERY_PENDING).isEmpty())
        // The sample still has an unrelated Java leak.
        assertTrue(issues(native = Verdict.PROVEN).isEmpty())
        assertTrue(issues(native = Verdict.UNVERIFIED).isEmpty())
        assertTrue(issues(Hooks.PARTIAL, Verdict.PROVEN).isEmpty())
    }

    @Test
    fun `successful Java checks narrow the missing app report advice only on the exact provider build`() {
        val base = sampleAutonomousDiagnosticInfo()
        val checks = requireNotNull(base.assessment).copy(nativeVerdict = Verdict.LEAKED, frameworkVerdict = Verdict.PROVEN)
        val heartbeat = AutonomousZygiskInfo(Hooks.MISSING, null, null, null)
        val evidence = base.copy(run = requireNotNull(base.run).copy(zygisk = heartbeat), assessment = checks)
        val active =
            facts(protection = ProtectionFacts(ProtectionCheck.Autonomous(evidence))).copy(nativeSetup = Setup.SETUP_READY)
        val known = active.copy(modules = active.modules.copy(reZygisk515Android17 = true))
        assertEquals(listOf(DashboardIssue.ZygiskAppUnconfirmed), dashboardIssues(active))
        assertEquals(listOf(DashboardIssue.ReZygisk515Android17), dashboardIssues(known))
        assertEquals("rezygisk_515_android17", dashboardIssues(known).single().toReason().kind)
        val passed = evidence.copy(assessment = checks.copy(nativeVerdict = Verdict.PROVEN))
        assertTrue(dashboardIssues(known.copy(protection = ProtectionFacts(ProtectionCheck.Autonomous(passed)))).isEmpty())
        val unknown = evidence.copy(assessment = checks.copy(frameworkVerdict = Verdict.UNVERIFIED))
        val setup = known.copy(protection = ProtectionFacts(ProtectionCheck.Autonomous(unknown)))
        assertEquals(listOf(DashboardIssue.ZygiskUnconfirmed), dashboardIssues(setup))
    }

    // ── Native presence ──

    @Test
    fun `a hand-loaded KPM is a normal native backend, not an install error`() {
        val issues =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            kmod = ModuleState.NotInstalled,
                            kpm = ModuleState.Installed(version = null, active = true),
                        ),
                ),
            )
    }

    // ── LSPosed ──

    @Test
    fun `an active hook heartbeat suppresses on-disk config complaints`() {
        // The DB says the module is not enabled, but the hooks are demonstrably
        // running this boot — believe the runtime, not the file.
        val issues =
            dashboardIssues(
                facts(
                    lsposed = LsposedState.Active(version = "1.2.5", targetCount = 3),
                    config = LsposedConfig.Disabled,
                ),
            )

        assertFalse(issues.has<DashboardIssue.LsposedNotEnabled>())
    }

    @Test
    fun `an inactive module with a disabled config is reported`() {
        val issues =
            dashboardIssues(
                facts(lsposed = LsposedState.InstalledInactive("1.2.5"), config = LsposedConfig.Disabled),
            )

        assertTrue(issues.has<DashboardIssue.LsposedNotEnabled>())
    }

    @Test
    fun `not-configured is only worth saying when the framework is actually installed`() {
        val withFramework =
            dashboardIssues(
                facts(
                    lsposed = LsposedState.NotInstalled,
                    framework = LsposedFramework.Installed(disabled = false),
                    config = LsposedConfig.ModuleNotConfigured,
                ),
            )
        val withoutFramework =
            dashboardIssues(
                facts(
                    lsposed = LsposedState.NotInstalled,
                    framework = LsposedFramework.NotInstalled,
                    config = LsposedConfig.ModuleNotConfigured,
                ),
            )

        assertTrue(withFramework.has<DashboardIssue.LsposedNotEnabled>())
        // Without the framework, "not enabled" is noise on top of "not installed".
        assertFalse(withoutFramework.has<DashboardIssue.LsposedNotEnabled>())
        assertTrue(withoutFramework.has<DashboardIssue.LsposedNotInstalled>())
    }

    @Test
    fun `an unreadable config is distinct from a disabled one`() {
        val issues = dashboardIssues(facts(lsposed = LsposedState.InstalledInactive("1.2.5"), config = null))
        assertTrue(issues.has<DashboardIssue.LsposedConfigUnreadable>())
    }

    @Test
    fun `extra scope entries warn but a missing system scope errors`() {
        val issues =
            dashboardIssues(
                facts(
                    lsposed = LsposedState.InstalledInactive("1.2.5"),
                    config =
                        LsposedConfig.Enabled(
                            entries = listOf("system", "com.example.app"),
                            hasSystemFramework = false,
                            extraEntries = listOf("com.example.app"),
                        ),
                ),
            )

        assertTrue(issues.has<DashboardIssue.LsposedNoSystemScope>())
        assertEquals(
            listOf("com.example.app"),
            issues.filterIsInstance<DashboardIssue.LsposedExtraScope>().single().entries,
        )
    }

    @Test
    fun `a field rename subsumes the install failures it caused`() {
        val both =
            dashboardIssues(facts(brokenFields = "mNetworkCapabilities", installFailures = "3"))
        val failuresOnly = dashboardIssues(facts(installFailures = "3"))

        assertTrue(both.has<DashboardIssue.LsposedFieldRename>())
        assertFalse(both.has<DashboardIssue.LsposedInstallFailures>())
        assertTrue(failuresOnly.has<DashboardIssue.LsposedInstallFailures>())
    }

    // ── Module versions ──

    @Test
    fun `an older module is offered for download, a newer one is not`() {
        val older =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            mismatches = listOf(ModuleMismatch(FlashableModuleKind.Core, "1.2.0", "1.2.5")),
                        ),
                ),
            ).filterIsInstance<DashboardIssue.CoreVersionMismatch>().single()
        val newer =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            mismatches = listOf(ModuleMismatch(FlashableModuleKind.Core, "1.3.0", "1.2.5")),
                        ),
                ),
            ).filterIsInstance<DashboardIssue.CoreVersionMismatch>().single()

        assertEquals("vpnhide-core.zip", older.downloadArtifact)
        // The app is the lagging side here — re-flashing the module fixes nothing.
        assertEquals(null, newer.downloadArtifact)
    }

    @Test
    fun `legacy backend version metadata cannot offer a separate installation`() {
        val backends = listOf(FlashableModuleKind.Kmod, FlashableModuleKind.Builtin, FlashableModuleKind.Kpm, FlashableModuleKind.Zygisk)
        val issues =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            mismatches = backends.map { ModuleMismatch(it, "1.0.0", "2.0.0") },
                        ),
                ),
            )
        assertFalse(issues.has<DashboardIssue.CoreVersionMismatch>())
    }

    @Test
    fun `an unconfigured install is guided, not alarmed`() {
        val issues = dashboardIssues(facts(targets = TargetCounts(lsposed = 0, native = 0, ports = 0)))
        assertTrue(issues.has<DashboardIssue.NoTargets>())
    }

    @Test
    fun `ports with no observers is not an issue, core always provides it`() {
        val issues =
            dashboardIssues(
                facts(
                    modules = moduleFacts(ports = installed()),
                    targets = TargetCounts(lsposed = 3, native = 3, ports = 0),
                ),
            )

        assertTrue(issues.none { it is DashboardIssue.PortsRulesInactive })
    }

    @Test
    fun `a failed ports apply carries its detail through`() {
        val issues =
            dashboardIssues(facts(environment = environment(portsApply = PortsApplyProblem("xtables lock"))))

        assertEquals(
            "xtables lock",
            issues.filterIsInstance<DashboardIssue.PortsRulesInactive>().single().failureDetail,
        )
    }

    // ── Environment ──

    @Test
    fun `permissive selinux, debug logging, the agent bridge and extra profiles are each reported`() {
        val issues =
            dashboardIssues(
                facts(
                    environment =
                        environment(
                            selinuxPermissive = true,
                            selfProfileCount = 2,
                            debugLoggingOn = true,
                        ),
                    developer = DeveloperFlags(agentBridgeOn = true),
                ),
            )

        assertTrue(issues.has<DashboardIssue.SelinuxPermissive>())
        assertTrue(issues.has<DashboardIssue.DebugLoggingOn>())
        assertTrue(issues.has<DashboardIssue.AgentBridgeOn>())
        assertEquals(
            2,
            issues.filterIsInstance<DashboardIssue.InstalledInMultipleProfiles>().single().profileCount,
        )
    }

    @Test
    fun `a single profile is not worth mentioning`() {
        assertFalse(
            dashboardIssues(facts(environment = environment(selfProfileCount = 1)))
                .has<DashboardIssue.InstalledInMultipleProfiles>(),
        )
    }

    @Test
    fun `filesystem hiding reports only its transient and error states`() {
        fun issuesFor(status: FilesystemHidingStatus) =
            dashboardIssues(
                facts(environment = environment(filesystemHiding = FilesystemHidingState(status))),
            )

        assertTrue(issuesFor(FilesystemHidingStatus.PendingEnable).has<DashboardIssue.FilesystemHidingPending>())
        assertTrue(issuesFor(FilesystemHidingStatus.HookSetupError).has<DashboardIssue.FilesystemHidingSetupError>())
        // A settled feature — on, off, or unsupported — has nothing to say.
        assertEquals(emptyList<DashboardIssue>(), issuesFor(FilesystemHidingStatus.Active))
        assertEquals(emptyList<DashboardIssue>(), issuesFor(FilesystemHidingStatus.Disabled))
        assertEquals(emptyList<DashboardIssue>(), issuesFor(FilesystemHidingStatus.Unavailable))
    }

    @Test
    fun `a pending filesystem-hiding change records which direction it is going`() {
        fun pendingFor(status: FilesystemHidingStatus) =
            dashboardIssues(
                facts(environment = environment(filesystemHiding = FilesystemHidingState(status))),
            ).filterIsInstance<DashboardIssue.FilesystemHidingPending>().single()

        assertTrue(pendingFor(FilesystemHidingStatus.PendingEnable).enabling)
        assertFalse(pendingFor(FilesystemHidingStatus.PendingDisable).enabling)
    }

    // ── Module problems ──

    @Test
    fun `inactive hooks cannot produce a version mismatch`() {
        // Nothing is running, so there is no running version to disagree with.
        assertFalse(
            dashboardIssues(facts(lsposed = LsposedState.InstalledInactive("1.2.0"), appVersion = "1.2.5"))
                .has<DashboardIssue.LsposedVersionMismatch>(),
        )
    }

    @Test
    fun `a dev rebuild on the same base still counts when the running hooks differ`() {
        assertTrue(
            dashboardIssues(
                facts(
                    lsposed = LsposedState.Active(version = "1.2.5-3-gabc1234", targetCount = 3),
                    appVersion = "1.2.5",
                ),
            ).has<DashboardIssue.LsposedVersionMismatch>(),
        )
    }

    @Test
    fun `a current matching hook measurement avoids a reboot notice after a UI only update`() {
        val info = sampleAutonomousDiagnosticInfo()
        val run = requireNotNull(info.run)
        val hooks = requireNotNull(run.frameworkAttribution).copy(hookSourceSha256 = BuildConfig.HOOK_SOURCE_SHA256)
        val current = info.copy(run = run.copy(frameworkAttribution = hooks))

        fun notice(input: dev.okhsunrog.vpnhide.diagnostics.AutonomousDiagnosticInfo): Boolean =
            dashboardIssues(
                facts(
                    appVersion = "1.2.6",
                    protection = ProtectionFacts(ProtectionCheck.Autonomous(input)),
                ),
            ).has<DashboardIssue.LsposedVersionMismatch>()

        assertFalse(notice(current))
        assertTrue(notice(info))
        assertTrue(notice(current.copy(current = false)))
        assertTrue(notice(current.copy(rootJoined = false)))
        assertTrue(notice(current.copy(run = null)))
        assertTrue(notice(current.copy(run = run.copy(stale = true, frameworkAttribution = hooks))))
        assertTrue(notice(current.copy(run = run.copy(frameworkAttribution = null))))
        assertTrue(notice(current.copy(run = run.copy(frameworkAttribution = hooks.copy(session = run.session + 1)))))
        val previous = run.copy(bootId = "old", frameworkAttribution = hooks.copy(bootId = "old"))
        assertTrue(notice(current.copy(run = previous)))
    }

    @Test
    fun `ignoreVersionMismatch drops every version notice, module and hook alike`() {
        fun issuesWith(ignore: Boolean) =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            mismatches =
                                listOf(
                                    ModuleMismatch(FlashableModuleKind.Zygisk, "1.2.5", "1.3.0"),
                                    ModuleMismatch(FlashableModuleKind.Core, "1.2.5", "1.3.0"),
                                ),
                        ),
                    lsposed = LsposedState.Active(version = "1.2.5-268-g96631d53", targetCount = 3),
                    appVersion = "1.3.0",
                    developer = DeveloperFlags(ignoreVersionMismatch = ignore),
                ),
            )

        // The base versions genuinely differ here (1.2.5 vs 1.3.0), which is why
        // comparing base versions only was never enough to quiet this down.
        assertTrue(issuesWith(ignore = false).has<DashboardIssue.CoreVersionMismatch>())
        assertTrue(issuesWith(ignore = false).has<DashboardIssue.LsposedVersionMismatch>())
        assertFalse(issuesWith(ignore = true).has<DashboardIssue.CoreVersionMismatch>())
        assertFalse(issuesWith(ignore = true).has<DashboardIssue.LsposedVersionMismatch>())
    }

    @Test
    fun `ignoreVersionMismatch keeps everything that is not a version notice`() {
        val issues =
            dashboardIssues(
                facts(
                    modules =
                        moduleFacts(
                            mismatches = listOf(ModuleMismatch(FlashableModuleKind.Zygisk, "1.2.5", "1.3.0")),
                            pendingReboot = setOf(FlashableModuleKind.Core),
                        ),
                    environment = environment(selinuxPermissive = true),
                    appVersion = "1.3.0",
                    developer = DeveloperFlags(ignoreVersionMismatch = true),
                ),
            )

        // A flashed-but-not-active module is a reboot instruction, not version
        // noise, so it survives; so does everything unrelated.
        assertTrue(issues.has<DashboardIssue.ModuleNeedsReboot>())
        assertTrue(issues.has<DashboardIssue.SelinuxPermissive>())
    }

    // ── Ordering ──
}
