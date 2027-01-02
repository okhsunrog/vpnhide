package dev.okhsunrog.vpnhide.maintenance

import dev.okhsunrog.vpnhide.ModuleState
import dev.okhsunrog.vpnhide.R
import dev.okhsunrog.vpnhide.settings.CoreInstallMethod
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.nio.file.Files

class CoreInstallerTest {
    @get:Rule val temp = TemporaryFolder()

    @Test
    fun `a hidden manager never silently switches to the direct installer`() {
        assertTrue(managerChoices(CoreInstallMethod.ROOT_MANAGER, emptyList()).isEmpty())
        assertEquals(RootManager.entries, managerChoices(CoreInstallMethod.DIRECT_ROOT, emptyList()))
        for (method in CoreInstallMethod.entries) {
            val known = listOf(RootManager.KernelSuNext)
            assertEquals(known, managerChoices(method, known))
            val multiple = listOf(RootManager.APatch, RootManager.Magisk)
            assertEquals(multiple, managerChoices(method, multiple))
        }
    }

    @Test
    fun `ZIP recipients with a kernel flasher explicitly target their module alias`() {
        assertEquals("com.kowx712.supermanager", RootManager.KowSu.packageName)
        assertEquals("me.weishu.kernelsu.FlashModule", RootManager.KowSu.moduleActivity)
        assertEquals("com.rifsxd.ksunext.FlashModule", RootManager.KernelSuNext.moduleActivity)
    }

    @Test
    fun `direct buttons name the privilege before the tap`() {
        val install = CoreSource.Paired("ignored")
        val update = CoreSource.Update("ignored", "ignored", "2.0.2")
        assertEquals(R.string.core_install_start, installLabel(install, CoreInstallMethod.ROOT_MANAGER))
        assertEquals(R.string.core_install_update, installLabel(update, CoreInstallMethod.ROOT_MANAGER))
        assertEquals(R.string.core_install_root, installLabel(install, CoreInstallMethod.DIRECT_ROOT))
        assertEquals(R.string.core_update_root, installLabel(update, CoreInstallMethod.DIRECT_ROOT))
    }

    @Test
    fun `return from the manager follows observed staging without converting a failure to success`() {
        val current = ModuleState.Installed(version = "2.0.6", active = true)
        val pending = current.copy(pendingReboot = true)
        assertEquals(InstallResult.ManagerOpened, InstallResult.ManagerOpened.onUpdateReturn(null))
        assertEquals(InstallResult.ManagerOpened, InstallResult.ManagerOpened.onUpdateReturn(current))
        assertEquals(InstallResult.ManagerStaged, InstallResult.ManagerOpened.onUpdateReturn(pending))
        for (result in listOf(InstallResult.Unknown, InstallResult.Refused, InstallResult.RootUnavailable)) {
            assertEquals(result, result.onUpdateReturn(pending))
        }
    }

    @Test
    fun `only a witnessed zero exit means the command was submitted`() {
        assertEquals(InstallResult.RootUnavailable, installResult("", 13))
        assertEquals(InstallResult.ManagerUnavailable, installResult("missing", 1))
        assertEquals(InstallResult.Pending, installResult("pending", 1))
        assertEquals(InstallResult.Submitted, installResult("dispatch", 0))
        assertEquals(InstallResult.Unknown, installResult("dispatch", 1))
        assertEquals(InstallResult.Unknown, installResult("", 0))
        assertEquals(InstallResult.Unknown, installResult(null, 0))
        assertEquals(InstallResult.Unknown, installResult("dispatch\nerror", 0))
    }

    @Test
    fun `only the selected manager receives the verified cache path`() {
        val path = cachedArchive(temp.newFolder("cache"), "a".repeat(64))
        val commands =
            mapOf(
                RootManager.Magisk to "\"/data/adb/magisk/magisk\" --install-module",
                RootManager.KernelSu to "\"/data/adb/ksud\" module install",
                RootManager.KernelSuNext to "\"/data/adb/ksud\" module install",
                RootManager.KowSu to "\"/data/adb/ksud\" module install",
                RootManager.SukiSuNova to "\"/data/adb/ksud\" module install",
                RootManager.BakaSu to "\"/data/adb/ksud\" module install",
                RootManager.APatch to "\"/data/adb/apd\" module install",
                RootManager.FolkPatch to "\"/data/adb/apd\" module install",
            )
        assertEquals(RootManager.entries.toSet(), commands.keys)
        for ((manager, expected) in commands) {
            val script = installCommand(manager, path)
            assertEquals(1, script.lines().count { it.startsWith("exec ") })
            assertEquals("exec $expected '${path.absolutePath}' >/dev/null 2>&1", script.lines().last())
            assertTrue(script.indexOf("modules_update/vpnhide_core") in 0 until script.indexOf("echo dispatch"))
        }
    }

    @Test
    fun `Android user zero may alias the private cache but the archive cannot be redirected`() {
        val data = temp.newFolder("data")
        val user = temp.newFolder("user")
        val zero = Files.createSymbolicLink(user.resolve("0").toPath(), data.toPath()).toFile()
        val archive = cachedArchive(zero.resolve("app/cache"), "d".repeat(64))
        assertEquals(archive.canonicalFile, archive)
        assertTrue(installCommand(RootManager.Magisk, archive).contains("'${archive.path}'"))
        Files.createSymbolicLink(archive.toPath(), temp.newFile("other.zip").toPath())
        assertThrows(InvalidCoreDownload::class.java) {
            cachedArchive(zero.resolve("app/cache"), "d".repeat(64))
        }
    }

    @Test
    fun `installer rejects metacharacters aliases and unexpected filenames`() {
        val root = temp.newFolder("cache")
        val valid = cachedArchive(root, "b".repeat(64))
        val outside = temp.newFile("unverified.zip")
        for (file in listOf(
            outside,
            File(valid.parentFile, "../vpnhide-core.zip"),
            File(valid.path.replace("/cache/", "/bad'path/cache/")),
            File(valid.path.replace("/cache/", "/bad;path/cache/")),
            File(valid.path.replace("/cache/", "/bad\npath/cache/")),
            File(valid.path.replace("core-install", "exports")),
            File(valid.path.replace("b".repeat(64), "z".repeat(64))),
        )) {
            assertThrows(IllegalArgumentException::class.java) { installCommand(RootManager.Magisk, file) }
        }
        Files.createSymbolicLink(valid.toPath(), outside.toPath())
        assertThrows(IllegalArgumentException::class.java) { installCommand(RootManager.Magisk, valid) }
    }
}
