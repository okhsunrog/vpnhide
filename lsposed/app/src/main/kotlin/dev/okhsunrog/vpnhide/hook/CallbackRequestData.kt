package dev.okhsunrog.vpnhide.hook

/** The request registered by the caller can differ from the current internal
 * request. Even enumerating fields can fail on an older Android release when
 * Connectivity Mainline references a type missing from the framework. */
internal inline fun <reified Request : Any> resolveCallbackRequest(
    info: Any,
    call: (Any, String) -> Any?,
): Request? {
    val original = runCatching { call(info, "getNetworkRequestForCallback") }.getOrNull()
    if (original is Request) return original

    // Older services store a request or a list under varying field names.
    var owner: Class<*>? = info.javaClass
    while (owner != null && owner != Any::class.java) {
        val fields =
            try {
                owner.declaredFields
            } catch (_: LinkageError) {
                return null
            }
        for (field in fields) {
            val value =
                runCatching {
                    field.isAccessible = true
                    field.get(info)
                }.getOrNull()
            if (value is Request) return value
            if (value is List<*>) value.firstOrNull { it is Request }?.let { return it as Request }
        }
        owner = owner.superclass
    }
    return null
}
