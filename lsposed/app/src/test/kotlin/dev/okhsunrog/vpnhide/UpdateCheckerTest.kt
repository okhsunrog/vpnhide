package dev.okhsunrog.vpnhide

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.vpnhide_core_ffi.UpdateTarget
import uniffi.vpnhide_core_ffi.parsePublishedRelease
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL

// Exercise the installed client against an independently constructed release announcement.
internal const val TEST_FEED_RPC = 57

class CoreRecoveryTest {
    @Test
    fun `only a public Core release offers a direct ZIP and RPC mismatch offers both files`() {
        val releases = "https://github.com/okhsunrog/vpnhide/releases"
        assertEquals("$releases/download/v2.0.0/vpnhide-core.zip", coreRecoveryUrl("v2.0.0", needsPair = false))
        assertEquals("$releases/download/v2.0.0-rc.3/vpnhide-core.zip", coreRecoveryUrl("2.0.0-rc.3", needsPair = false))
        assertEquals(releases, coreRecoveryUrl("2.0.0-rc.3", needsPair = true))
        assertEquals("$releases/latest", coreRecoveryUrl("2.1.0", needsPair = true))
        for (version in listOf("1.3.1", "1.3.1-430-g9241ed0b", "2.0.0-dirty", "2.0.0-rc1", "2.0.0/extra", "")) {
            assertNull(coreRecoveryUrl(version, needsPair = false))
            assertNull(coreRecoveryUrl(version, needsPair = true))
        }
    }
}

class NormalizeVersionTest {
    @Test
    fun `strips leading v prefix`() {
        assertEquals("0.6.2", normalizeVersion("v0.6.2"))
        assertEquals("0.6.2", normalizeVersion("0.6.2"))
    }

    @Test
    fun `trims surrounding whitespace`() {
        assertEquals("0.6.2", normalizeVersion("  0.6.2  "))
        assertEquals("0.6.2", normalizeVersion("\n0.6.2\t"))
    }

    @Test
    fun `does not strip inner v`() {
        assertEquals("0.6.2-rcv1", normalizeVersion("0.6.2-rcv1"))
    }

    @Test
    fun `preserves git-describe dev suffix`() {
        assertEquals("0.6.2-14-g1f2205e", normalizeVersion("0.6.2-14-g1f2205e"))
    }
}

class VersionsMismatchFullTest {
    @Test
    fun `identical full versions do not mismatch`() {
        assertFalse(versionsMismatchFull("0.6.2", "0.6.2"))
        assertFalse(versionsMismatchFull("0.6.2-14-g1f2205e", "0.6.2-14-g1f2205e"))
    }

    @Test
    fun `v-prefix difference does not mismatch`() {
        assertFalse(versionsMismatchFull("v0.6.2", "0.6.2"))
    }

    @Test
    fun `dev build on top of release does mismatch under full compare`() {
        // The whole point of full-compare: a dev APK rebuilt past the tag runs
        // a different hook than the released module/system_server still holds.
        assertTrue(versionsMismatchFull("0.6.2", "0.6.2-14-g1f2205e"))
        assertTrue(versionsMismatchFull("0.6.2-14-g1f2205e", "0.6.2"))
    }

    @Test
    fun `two dev builds on same base but different commit do mismatch`() {
        assertTrue(versionsMismatchFull("0.6.2-3-gabc1234", "0.6.2-14-g1f2205e"))
    }

    @Test
    fun `different release versions do mismatch`() {
        assertTrue(versionsMismatchFull("0.6.1", "0.6.2"))
    }

    @Test
    fun `null module version never mismatches`() {
        assertFalse(versionsMismatchFull(null, "0.6.2-14-g1f2205e"))
    }
}

class ComponentUpdateTest {
    @Test
    fun `a candidate finds stable once and no candidate enters the feed`() {
        val rc = "2.0.0-rc.1"
        val stable = "2.0.0"
        val raw = """{"release":"2.0.0","apk":"2.0.0","core":"2.0.0","rpc":$TEST_FEED_RPC}"""
        assertNull(parsePublishedRelease(raw.replace(stable, rc).toByteArray()))
        requireNotNull(parsePublishedRelease(raw.toByteArray())).use { feed ->
            val both = requireNotNull(feed.notification(rc, rc, null))
            assertEquals(UpdateTarget.BOTH, both.target)
            assertTrue(both.url.endsWith("/tag/v2.0.0"))
            assertNull(feed.notification(stable, rc, both.notificationKey))
            assertNull(feed.notification(rc, stable, both.notificationKey))
            assertEquals(UpdateTarget.APK, feed.offer(rc, stable)?.target)
            assertEquals(UpdateTarget.CORE, feed.offer(stable, rc)?.target)
            assertNull(feed.offer(stable, stable))
        }
    }

    @Test
    fun `a pending reboot defers only Core until the manager promotes or cancels the installation`() {
        val raw = """{"release":"2.0.2","apk":"2.0.1","core":"2.0.2","rpc":$TEST_FEED_RPC}"""
        requireNotNull(parsePublishedRelease(raw.toByteArray())).use { feed ->
            val module = ModuleState.Installed(version = "2.0.2", active = true)
            val staged = module.copy(pendingReboot = true)
            val pending = coreVersionForUpdate("2.0.0", staged)
            assertNull(feed.offer("2.0.1", pending))
            assertNull(feed.notification("2.0.1", pending, null))
            assertEquals(UpdateTarget.APK, feed.offer("2.0.0", pending)?.target)
            assertEquals(UpdateTarget.CORE, feed.offer("2.0.1", coreVersionForUpdate("2.0.0", module))?.target)
            assertNull(feed.offer("2.0.1", coreVersionForUpdate("2.0.2", module)))
            assertNull(coreVersionForUpdate(null, module))
        }
    }

    @Test
    fun `a failed feed is distinct from a successful check without an offer`() {
        val data = """{"release":"2.0.1","apk":"2.0.1","core":"2.0.0","rpc":$TEST_FEED_RPC}""".toByteArray()
        val ok = TestFeed(200, data)
        val feed =
            fetchRelease {
                assertEquals("https://raw.githubusercontent.com/okhsunrog/vpnhide/main/update-json/release.json", it)
                ok
            }
        requireNotNull(feed).use { assertNull(it.offer("2.0.1", "2.0.0")) }
        assertTrue(ok.closed)
        assertFalse(ok.instanceFollowRedirects)
        for (error in listOf(TestFeed(302, data), TestFeed(404, data), TestFeed(200, ByteArray(5000)), TestFeed(200, null))) {
            assertNull(fetchRelease { error })
            assertTrue(error.closed)
        }
    }

    @Test
    fun `one cached announcement follows both update orders across the bindings`() {
        val raw = """{"release":"2.0.2","apk":"2.0.1","core":"2.0.2","rpc":$TEST_FEED_RPC}"""
        requireNotNull(parsePublishedRelease(raw.toByteArray())).use { feed ->
            val initial = requireNotNull(feed.offer("2.0.0", "2.0.0"))
            val notified = initial.notificationKey
            assertNull(feed.notification("2.0.0", "2.0.0", notified))
            assertNull(feed.notification("2.0.0", null, notified))
            assertNull(feed.notification("2.0.1", "2.0.0", notified))
            assertEquals(UpdateTarget.BOTH, feed.notification("2.0.0", "2.0.0", "2.0.1")?.target)
            assertEquals(UpdateTarget.CORE, feed.notification("2.0.1", "2.0.0", "both/2.0.1/2.0.1")?.target)
            assertEquals(UpdateTarget.BOTH, initial.target)
            assertEquals("https://github.com/okhsunrog/vpnhide/releases/tag/v2.0.2", initial.url)
            assertEquals("2.0.1", initial.apkVersion)
            assertEquals("2.0.2", initial.coreVersion)
            val onlyCore = requireNotNull(feed.offer("2.0.1", "2.0.0"))
            assertEquals(UpdateTarget.CORE, onlyCore.target)
            assertTrue(onlyCore.url.endsWith("/v2.0.2/vpnhide-core.zip"))
            assertEquals(UpdateTarget.APK, feed.offer("2.0.0", "2.0.2")?.target)
            assertEquals(UpdateTarget.APK, feed.offer("2.0.0", null)?.target)
            assertNull(feed.offer("2.0.1", "2.0.2"))
            assertNull(feed.offer("2.0.2-15-gfe12-dirty", "2.0.3"))
            assertNull(feed.offer("2.0.1", null))
        }
    }

    @Test
    fun `invalid announcements are not successful checks`() {
        assertNull(parsePublishedRelease(byteArrayOf()))
        assertNull(parsePublishedRelease("""{"tag_name":"v2.0.2","assets":[]}""".toByteArray()))
        assertNull(parsePublishedRelease("""{"release":"../url","apk":"2.0.1","core":"2.0.2","rpc":$TEST_FEED_RPC}""".toByteArray()))
    }

    @Test
    fun `a response with no usable length remains bounded`() {
        val bytes = byteArrayOf(1, 2, 3)
        assertTrue(bytes.contentEquals(ByteArrayInputStream(bytes).readBoundedBytes(3)))
        assertNull(ByteArrayInputStream(bytes).readBoundedBytes(2))
        val stalled =
            object : InputStream() {
                override fun read(): Int = error("no one-byte reads")

                override fun read(
                    b: ByteArray,
                    off: Int,
                    len: Int,
                ): Int = 0
            }
        assertNull(stalled.readBoundedBytes(6))
    }
}

private class TestFeed(
    private val status: Int,
    private val payload: ByteArray?,
) : HttpURLConnection(URL("https://example.invalid/")) {
    var closed = false

    override fun connect() = Unit

    override fun disconnect() {
        closed = true
    }

    override fun usingProxy() = false

    override fun getResponseCode() = status

    override fun getInputStream(): InputStream {
        check(status == 200)
        return payload?.inputStream() ?: throw SocketTimeoutException()
    }
}
