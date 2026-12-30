package dev.okhsunrog.vpnhide

import java.io.InputStream

/** Read at most one byte past the format's limit, even without a content length. */
internal fun InputStream.readBoundedBytes(limit: Int): ByteArray? {
    val bytes = ByteArray(limit + 1)
    var size = 0
    while (size < bytes.size) {
        val count = read(bytes, size, bytes.size - size)
        if (count < 0) break
        if (count == 0) return null
        size += count
    }
    return if (size <= limit) bytes.copyOf(size) else null
}
