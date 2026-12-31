package dev.okhsunrog.vpnhide.maintenance

import dev.okhsunrog.vpnhide.UpdateCheckCache
import dev.okhsunrog.vpnhide.fetchRelease
import dev.okhsunrog.vpnhide.readBoundedBytes
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import uniffi.vpnhide_core_ffi.AvailableUpdate
import uniffi.vpnhide_core_ffi.PublishedRelease
import uniffi.vpnhide_core_ffi.SignedCoreDownload
import uniffi.vpnhide_core_ffi.UpdateTarget
import uniffi.vpnhide_core_ffi.authenticateCoreDownload
import uniffi.vpnhide_core_ffi.coreReplacementEnvelopeLimit
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.file.Files
import java.util.zip.ZipFile

internal sealed interface CoreSource {
    val zipUrl: String

    data class Paired(
        override val zipUrl: String,
    ) : CoreSource

    data class Update(
        override val zipUrl: String,
        /** Null only for an update paired with the APK's embedded descriptor. */
        val descriptorUrl: String?,
        val version: String,
    ) : CoreSource
}

internal fun AvailableUpdate.coreSource(): CoreSource.Update? =
    if (target == UpdateTarget.CORE) CoreSource.Update(url, coreDescriptorUrl, coreVersion) else null

/** A missing Core can close the Dashboard before its first feed request
 * completes. Resolve a reused APK on the explicit install tap, on the IO
 * dispatcher. Never retarget an update the user already selected. */
internal fun CoreSource.forInstall(
    apk: String,
    cached: PublishedRelease? = UpdateCheckCache.release.value,
    fetch: () -> PublishedRelease? = { fetchRelease() },
): CoreSource {
    if (this is CoreSource.Update) return this
    val update = if (cached != null) cached.coreForInstall(apk) else fetch()?.use { it.coreForInstall(apk) }
    return update?.coreSource() ?: this
}

internal class InvalidCoreDownload : IOException()

private fun URL.checkReleaseHost() {
    val https = protocol == "https" && userInfo == null && (port == -1 || port == 443)
    if (!https || (host != "github.com" && !host.endsWith(".githubusercontent.com"))) {
        throw IOException("Unexpected asset host")
    }
}

private fun HttpURLConnection.redirect(from: URL): URL =
    URL(from, getHeaderField("Location") ?: throw IOException("Missing asset location"))

internal fun <T> readReleaseAsset(
    address: String,
    open: (URL) -> HttpURLConnection = { it.openConnection() as HttpURLConnection },
    read: (InputStream) -> T,
): T {
    var url = URL(address)
    repeat(4) {
        url.checkReleaseHost()
        val connection = open(url)
        try {
            connection.instanceFollowRedirects = false
            connection.connectTimeout = 10_000
            connection.readTimeout = 30_000
            connection.setRequestProperty("Accept-Encoding", "identity")
            when (connection.responseCode) {
                HttpURLConnection.HTTP_OK -> {
                    return connection.inputStream.use(read)
                }

                301, 302, 303, 307, 308 -> {
                    url = connection.redirect(url)
                }

                else -> {
                    throw IOException("Asset unavailable")
                }
            }
        } finally {
            connection.disconnect()
        }
    }
    throw IOException("Too many redirects")
}

/** The only input accepted by either installer. A picker URI or an arbitrary file cannot construct one. */
internal class VerifiedCoreArchive private constructor(
    val file: File,
) {
    companion object {
        suspend fun download(
            cache: File,
            source: CoreSource,
            pairedDescriptor: () -> InputStream,
            open: (URL) -> HttpURLConnection = { it.openConnection() as HttpURLConnection },
        ): VerifiedCoreArchive {
            currentCoroutineContext().ensureActive()
            val readDescriptor = { input: InputStream -> input.readBoundedBytes(coreReplacementEnvelopeLimit().toInt()) }
            val remote = (source as? CoreSource.Update)?.descriptorUrl
            val descriptor =
                if (remote == null) {
                    pairedDescriptor().use(readDescriptor)
                } else {
                    readReleaseAsset(remote, open, readDescriptor)
                } ?: throw InvalidCoreDownload()
            val signed = authenticateCoreDownload(descriptor) ?: throw InvalidCoreDownload()
            val job = currentCoroutineContext()
            return signed.use {
                job.ensureActive()
                val destination = cachedArchive(cache, signed.packageHash())
                val verified = { file: File ->
                    signed.verifyFile(file.path) && (source !is CoreSource.Update || signed.matchesArchive(file, source.version))
                }
                if (!destination.isFile || !verified(destination)) {
                    readReleaseAsset(source.zipUrl, open) { input ->
                        stageCoreArchive(destination, input, signed.packageBytes().toLong(), job::ensureActive, verified)
                    }
                }
                job.ensureActive()
                VerifiedCoreArchive(destination)
            }
        }
    }
}

private fun SignedCoreDownload.matchesArchive(
    file: File,
    version: String,
): Boolean =
    ZipFile(file).use { archive ->
        val entry = archive.getEntry("module.prop") ?: return false
        val data = archive.getInputStream(entry).use { it.readBoundedBytes(propertyBytes().toInt()) } ?: return false
        matchesVersion(data, version)
    }

/** Never replace bytes under an outstanding URI grant with a different build.
 * The name comes only from the authenticated descriptor. */
internal fun cachedArchive(
    cache: File,
    hash: String,
): File {
    // Inside an Android app /data/user/0 may point to /data/data. Resolve the
    // platform-provided base once, but never follow aliases below it.
    val directory = File(cache.canonicalFile, "core-install/$hash")
    val archive = File(directory, "vpnhide-core.zip")
    if (archive.canonicalFile != archive) throw InvalidCoreDownload()
    Files.createDirectories(directory.toPath())
    // Process death skips finally. A partial response is never resumed or shared.
    directory
        .listFiles { _, name -> name.startsWith("download-") && name.endsWith(".part") }
        ?.forEach { it.delete() }
    return archive
}

internal fun stageCoreArchive(
    destination: File,
    input: InputStream,
    expectedBytes: Long,
    checkActive: () -> Unit,
    verified: (File) -> Boolean,
): File {
    val temporary = File.createTempFile("download-", ".part", requireNotNull(destination.parentFile))
    try {
        temporary.outputStream().use { input.copyExactly(it, expectedBytes, checkActive) }
        checkActive()
        if (!verified(temporary)) throw InvalidCoreDownload()
        if (!temporary.renameTo(destination)) throw IOException("Core cache unavailable")
        return destination
    } finally {
        temporary.delete()
    }
}

private fun InputStream.copyExactly(
    output: OutputStream,
    expectedBytes: Long,
    checkActive: () -> Unit,
) {
    var remaining = expectedBytes
    val block = ByteArray(64 * 1024)
    while (remaining > 0) {
        checkActive()
        val count = read(block, 0, minOf(remaining, block.size.toLong()).toInt())
        if (count <= 0) throw InvalidCoreDownload()
        output.write(block, 0, count)
        remaining -= count
    }
    if (read() != -1) throw InvalidCoreDownload()
}
