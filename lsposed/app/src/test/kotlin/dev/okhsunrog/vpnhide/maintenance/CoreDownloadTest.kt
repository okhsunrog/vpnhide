package dev.okhsunrog.vpnhide.maintenance

import dev.okhsunrog.vpnhide.TEST_FEED_RPC
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.vpnhide_core_ffi.CoreMaintenanceStage
import uniffi.vpnhide_core_ffi.pairedCoreUpdate
import uniffi.vpnhide_core_ffi.parsePublishedRelease
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

class CoreDownloadTest {
    @get:Rule val temp = TemporaryFolder()

    private val hash = "a".repeat(64)
    private val bytes = byteArrayOf(1, 2, 3)

    @Test
    fun `a manually upgraded candidate uses its own signed descriptor and refuses a downgrade`() {
        val first = "2.0.0-rc.1"
        val next = "2.0.0-rc.2"
        val source = requireNotNull(pairedCoreUpdate(next, first)?.coreSource())
        assertEquals(next, source.version)
        assertTrue(source.zipUrl.endsWith("/v2.0.0-rc.2/vpnhide-core.zip"))
        assertNull(source.descriptorUrl)
        assertEquals(source, source.forInstall(next, null) { error("redirected candidate") })
        assertThrows(InvalidCoreDownload::class.java) {
            runBlocking {
                VerifiedCoreArchive.download(temp.newFolder(), source, { ByteArrayInputStream(bytes) }) {
                    error("download without an authenticated descriptor")
                }
            }
        }
        assertNull(pairedCoreUpdate(first, next))
        assertNull(pairedCoreUpdate(next, next))
        assertNull(pairedCoreUpdate(next, null))
        assertNull(pairedCoreUpdate(next, "2.0.0"))
        assertEquals("2.0.0", pairedCoreUpdate("2.0.0", next)?.coreSource()?.version)
    }

    @Test
    fun `first install can resolve a newer Core even if the dashboard never loaded`() {
        val paired = CoreSource.Paired(ZIP)
        val raw = """{"release":"2.0.4","apk":"2.0.1","core":"2.0.4","rpc":$TEST_FEED_RPC}""".toByteArray()
        val selected = paired.forInstall("2.0.1", null) { parsePublishedRelease(raw) }
        assertTrue(selected is CoreSource.Update)
        assertEquals("2.0.4", (selected as CoreSource.Update).version)
        assertTrue(selected.zipUrl.endsWith("/v2.0.4/vpnhide-core.zip"))
        assertTrue(requireNotNull(selected.descriptorUrl).endsWith("/v2.0.4/vpnhide-core.descriptor.json"))
        requireNotNull(parsePublishedRelease(raw)).use { feed ->
            assertEquals(selected, paired.forInstall("2.0.1", feed) { error("duplicate check") })
            assertEquals(paired, paired.forInstall("2.0.0", feed) { error("different APK") })
        }
        assertEquals(paired, paired.forInstall("2.0.1", null) { null })
        val explicit = CoreSource.Update(ZIP, "$ZIP.descriptor.json", "2.0.2")
        assertEquals(explicit, explicit.forInstall("2.0.1", null) { error("retargeted update") })
    }

    @Test
    fun `bounded download publishes only verified input and preserves previous bytes on refusal`() {
        val cache = temp.newFolder()

        fun stage(
            data: ByteArray,
            check: () -> Unit = {},
        ) = stageCoreArchive(cachedArchive(cache, hash), ByteArrayInputStream(data), 3, check) {
            it.readBytes().contentEquals(bytes)
        }

        val destination = stage(bytes)
        assertEquals(File(cache, "core-install/$hash/vpnhide-core.zip"), destination)
        val stale = File(destination.parentFile, "download-42.part").apply { writeBytes(bytes) }
        assertEquals(destination, cachedArchive(cache, hash))
        assertFalse(stale.exists())
        assertArrayEquals(bytes, destination.readBytes())
        assertThrows(CancellationException::class.java) { stage(bytes) { throw CancellationException() } }
        for (input in listOf(byteArrayOf(4, 5), byteArrayOf(4, 5, 6), byteArrayOf(4, 5, 6, 7))) {
            assertThrows(InvalidCoreDownload::class.java) { stage(input) }
            assertArrayEquals(bytes, destination.readBytes())
            assertEquals(listOf("vpnhide-core.zip"), requireNotNull(destination.parentFile?.list()).toList())
        }
    }

    @Test
    fun `broken paired descriptor cannot start a download or use a feed as an authority`() {
        val cache = temp.newFolder()
        assertThrows(InvalidCoreDownload::class.java) {
            runBlocking {
                VerifiedCoreArchive.download(cache, CoreSource.Paired(ZIP), { ByteArrayInputStream(bytes) }) {
                    error("untrusted ZIP request")
                }
            }
        }
        assertTrue(cache.list().isNullOrEmpty())
    }

    @Test
    fun `component updates refuse a bad descriptor before fetching code`() {
        val requested = mutableListOf<String>()
        val source = CoreSource.Update(ZIP, "$ZIP.descriptor.json", "2.0.2")
        assertThrows(InvalidCoreDownload::class.java) {
            runBlocking {
                VerifiedCoreArchive.download(temp.newFolder(), source, { error("used stale bootstrap target") }) {
                    requested.add(it.toString())
                    Response(it, 200)
                }
            }
        }
        assertEquals(listOf(source.descriptorUrl), requested)
    }

    @Test
    fun `only follow bounded secure redirects from the distribution host`() {
        val destinations = mutableListOf<Response>()

        fun get(location: String) =
            readReleaseAsset(ZIP, { url ->
                (if (destinations.isEmpty()) Response(url, 302, location) else Response(url, 200)).also(destinations::add)
            }) { it.readBytes() }

        assertArrayEquals(bytes, get("https://release-assets.githubusercontent.com/download?sig=opaque"))
        assertEquals(2, destinations.size)
        assertTrue(destinations.all { it.closed && !it.instanceFollowRedirects })
        for (target in listOf(
            "http://github.com/x",
            "https://github.com@evil.org/",
            "https://github.com.evil.org/",
            "https://github.com:9090/x",
        )) {
            destinations.clear()
            assertThrows(IOException::class.java) { get(target) }
            assertEquals(1, destinations.size)
            assertTrue(destinations.single().closed)
        }
    }

    @Test
    fun `incomplete requests and redirect loops never return a ZIP`() {
        for (status in listOf(206, 302, 404, 503)) {
            var attempts = 0
            assertThrows(IOException::class.java) {
                readReleaseAsset(ZIP, {
                    attempts++
                    Response(it, status, ZIP)
                }) { error("Unexpected response body for HTTP $status") }
            }
            assertTrue(attempts in 1..4)
        }
    }

    @Test
    fun `never offer a second install over an unfinished maintenance command`() {
        assertTrue(null.installerAvailable())
        assertTrue(CoreMaintenanceStage.VERIFIED.installerAvailable())
        assertTrue(CoreMaintenanceStage.FAILED_KNOWN.installerAvailable())
        for (stage in listOf(CoreMaintenanceStage.UNKNOWN, CoreMaintenanceStage.DISPATCHING, CoreMaintenanceStage.PENDING_RESTART)) {
            assertFalse(stage.installerAvailable())
        }
    }

    private inner class Response(
        url: URL,
        val code: Int,
        val next: String? = null,
    ) : HttpURLConnection(url) {
        var closed = false

        override fun connect() = Unit

        override fun disconnect() {
            closed = true
        }

        override fun usingProxy() = false

        override fun getResponseCode() = code

        override fun getHeaderField(name: String): String? = if (name == "Location") next else null

        override fun getInputStream() = ByteArrayInputStream(bytes)
    }

    private companion object {
        const val ZIP = "https://github.com/okhsunrog/vpnhide/releases/download/v2.0.2/vpnhide-core.zip"
    }
}
