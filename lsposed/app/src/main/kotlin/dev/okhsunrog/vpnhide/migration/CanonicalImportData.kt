package dev.okhsunrog.vpnhide.migration

import dev.okhsunrog.vpnhide.CanonicalConfig
import dev.okhsunrog.vpnhide.readBoundedBytes
import dev.okhsunrog.vpnhide.toCanonical
import uniffi.vpnhide_core_ffi.canonicalConfigMaxBytes
import uniffi.vpnhide_core_ffi.parseCanonicalImport
import java.io.InputStream

/** Shared Rust codec and self-target policy; persistence uses the ordinary Core command. */
internal fun parseImportedCanonicalConfig(
    raw: String,
    selfPkg: String,
): CanonicalConfig? = parseCanonicalImport(raw, selfPkg)?.toCanonical()

/** SAF byte adapter: use the shared admission limit before allocating an unbounded String. */
internal fun readCanonicalImportText(input: InputStream): String? =
    input.readBoundedBytes(canonicalConfigMaxBytes().toInt())?.toString(Charsets.UTF_8)
