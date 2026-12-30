package dev.okhsunrog.vpnhide

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.vpnhide_core_ffi.PublishedRelease

/**
 * Cache the published pair. The Dashboard re-evaluates it on every worker
 * change without a new network call or a stale "update Core" banner.
 */
internal object UpdateCheckCache {
    private const val STALE_MS = 6L * 60 * 60 * 1000
    private val latest = MutableStateFlow<PublishedRelease?>(null)
    val release: StateFlow<PublishedRelease?> = latest.asStateFlow()
    private var lastCheckMs: Long? = null
    private var inflight: Job? = null

    fun ensureFresh(scope: CoroutineScope) {
        val last = lastCheckMs
        if (inflight?.isActive == true || (last != null && System.currentTimeMillis() - last in 0 until STALE_MS)) return
        refresh(scope)
    }

    fun refresh(scope: CoroutineScope) {
        inflight?.cancel()
        inflight =
            scope.launch {
                val next = withContext(Dispatchers.IO) { fetchRelease() } ?: return@launch
                latest.value = next
                lastCheckMs = System.currentTimeMillis()
            }
    }
}
