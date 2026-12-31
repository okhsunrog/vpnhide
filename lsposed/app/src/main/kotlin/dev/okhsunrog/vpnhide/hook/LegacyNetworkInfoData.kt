package dev.okhsunrog.vpnhide.hook

/** An active-network lookup describes the network behind the visible handle.
 * The disconnected VPN entry belongs only to legacy type and list queries. */
internal inline fun <T> activeNetworkInfo(
    original: T?,
    typeOf: (T) -> Int,
    blocked: (T) -> Boolean,
    visibleInfo: () -> T?,
): T? {
    if (original == null || typeOf(original) != 17) return original
    if (blocked(original)) return null
    return visibleInfo()?.takeUnless { typeOf(it) == 17 }
}

/**
 * A legacy type query describes support/state, not the existence of a Network
 * handle. Keep absent/unchanged replies by identity, including OEM nulls.
 */
internal fun <T> normalizeLegacyVpnInfo(
    original: T?,
    requestedType: Int?,
    typeOf: (T) -> Int,
    isInactive: (T) -> Boolean,
    absentInfo: () -> T,
): T? {
    if (original == null) return null
    val type = typeOf(original)
    if (requestedType != 17 && type != 17) return original
    if (type == 17 && isInactive(original)) return original
    return absentInfo()
}

/** Observe the replaced element itself; a changed neighboring array item is not evidence. */
internal fun <T> normalizeLegacyVpnInfoObserved(
    original: T?,
    requestedType: Int?,
    typeOf: (T) -> Int,
    isInactive: (T) -> Boolean,
    normalized: (T) -> Unit,
    absentInfo: () -> T,
): T? {
    val result = normalizeLegacyVpnInfo(original, requestedType, typeOf, isInactive, absentInfo)
    if (original != null && result !== original) normalized(original)
    return result
}
