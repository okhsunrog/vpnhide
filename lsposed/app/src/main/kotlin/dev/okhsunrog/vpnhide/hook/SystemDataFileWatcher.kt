package dev.okhsunrog.vpnhide.hook

import android.os.FileObserver
import android.os.Handler
import android.os.HandlerThread
import android.system.Os
import java.util.concurrent.CopyOnWriteArrayList

// String path, not File: FileObserver(File, Int) is API 29+, while the
// FileObserver(String, Int) form works back to API 28 (Android 9).
private const val SYSTEM_DATA_DIR = "/data/system"

/** One observer per inode. FileObserver replaces a previous observer for the same path. */
internal fun watchSystemDataDir(
    extraEvents: Int = 0,
    onChange: (filename: String) -> Unit,
): FileObserver = SystemDataWatcher.subscribe(extraEvents, onChange)

private object SystemDataWatcher {
    private const val STANDARD_EVENTS = FileObserver.CREATE or FileObserver.CLOSE_WRITE or FileObserver.MOVED_TO
    private val listeners = SystemDataListeners { HookLog.e("system data listener failed: ${it.javaClass.simpleName}") }
    private val handler by lazy { Handler(HandlerThread("vpnhide-system-data").apply { start() }.looper) }
    private val observer by lazy {
        @Suppress("DEPRECATION")
        object : FileObserver(
            SYSTEM_DATA_DIR,
            STANDARD_EVENTS or MODIFY or DELETE or MOVED_FROM,
        ) {
            override fun onEvent(
                event: Int,
                path: String?,
            ) {
                if (path != null) listeners.dispatch(event, path)
            }
        }
    }

    @Synchronized fun subscribe(
        extraEvents: Int,
        onChange: (String) -> Unit,
    ): FileObserver {
        listeners.add(STANDARD_EVENTS or extraEvents, onChange)
        if (!started) {
            started = true
            observer.startWatching()
            handler.post(poll)
        }
        return observer
    }

    private var started = false
    private val stamps = mutableMapOf<String, List<Long>?>()
    private val poll =
        object : Runnable {
            override fun run() {
                for (name in listOf("vpnhide_config.json", FRAMEWORK_AUTHORITY_FILE)) {
                    val metadata = runCatching { Os.stat("$SYSTEM_DATA_DIR/$name") }.getOrNull()
                    val stamp = metadata?.let { listOf(it.st_ino, it.st_size, it.st_mtime) }
                    if (stamps.containsKey(name) && stamps[name] != stamp) {
                        listeners.dispatch(FileObserver.ALL_EVENTS, name)
                    }
                    stamps[name] = stamp
                }
                handler.postDelayed(this, 1_000)
            }
        }
}

/** Snapshot subscriptions so a failing callback cannot stop another consumer. */
internal class SystemDataListeners(
    private val onFailure: (Throwable) -> Unit,
) {
    private data class Listener(
        val mask: Int,
        val callback: (String) -> Unit,
    )

    private val listeners = CopyOnWriteArrayList<Listener>()

    fun add(
        mask: Int,
        callback: (String) -> Unit,
    ) {
        listeners.add(Listener(mask, callback))
    }

    fun dispatch(
        event: Int,
        path: String,
    ) {
        for (listener in listeners) {
            if (event and listener.mask != 0) {
                runCatching { listener.callback(path) }.onFailure(onFailure)
            }
        }
    }
}
