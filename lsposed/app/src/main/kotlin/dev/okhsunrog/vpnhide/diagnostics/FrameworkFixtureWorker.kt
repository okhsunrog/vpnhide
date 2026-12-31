package dev.okhsunrog.vpnhide.diagnostics

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkInfo
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Parcel
import android.os.Parcelable
import android.os.SystemClock
import dev.okhsunrog.vpnhide.BuildConfig
import dev.okhsunrog.vpnhide.legacyInfoFields
import dev.okhsunrog.vpnhide.legacyOrdinaryInfo
import dev.okhsunrog.vpnhide.networkForType
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import uniffi.vpnhide_core_ffi.CoreActiveNetworkObservation
import uniffi.vpnhide_core_ffi.CoreCapabilityFields
import uniffi.vpnhide_core_ffi.CoreCapabilitySample
import uniffi.vpnhide_core_ffi.CoreDiagnosticWorkerTask
import uniffi.vpnhide_core_ffi.CoreFrameworkObservation
import uniffi.vpnhide_core_ffi.CoreFrameworkPhase
import uniffi.vpnhide_core_ffi.CoreFrameworkTask
import uniffi.vpnhide_core_ffi.CoreHandlesSample
import uniffi.vpnhide_core_ffi.CoreLegacyCallWindow
import uniffi.vpnhide_core_ffi.CoreLegacyInfoSample
import uniffi.vpnhide_core_ffi.CoreLegacyInfosSample
import uniffi.vpnhide_core_ffi.CoreLegacyNetworkInfo
import uniffi.vpnhide_core_ffi.CoreLegacyOrdinary
import uniffi.vpnhide_core_ffi.CoreLegacyOrdinarySample
import uniffi.vpnhide_core_ffi.CoreLinkFields
import uniffi.vpnhide_core_ffi.CoreLinkSample
import uniffi.vpnhide_core_ffi.CoreOptionalHandleSample
import uniffi.vpnhide_core_ffi.CoreProbeError
import uniffi.vpnhide_core_ffi.CoreSession
import uniffi.vpnhide_core_ffi.CoreTextSample
import java.security.MessageDigest

/** ConnectivityManager calls from the Zygote app worker, including the legacy VPN lookup. */
internal suspend fun measureFrameworkFixture(
    context: Context,
    core: CoreSession,
    task: CoreDiagnosticWorkerTask,
) {
    val manager = context.getSystemService(ConnectivityManager::class.java)
    val callbackThread = HandlerThread("vpnhide-diagnostic-callbacks").apply { start() }
    try {
        val handler = Handler(callbackThread.looper)
        var previous: CoreFrameworkObservation? = null
        for (phase in listOf(
            CoreFrameworkPhase.PREPARED,
            CoreFrameworkPhase.RAW,
            CoreFrameworkPhase.PROTECTED,
            CoreFrameworkPhase.REVOKED,
        )) {
            val stage = "${task.session}-${phase.name.lowercase()}"
            val next =
                workerStage("$stage-advance") {
                    requireNotNull(core.frameworkWorkerStep(task, BuildConfig.HOOK_SOURCE_SHA256, phase, previous))
                }
            previous =
                coroutineScope {
                    val queriesFinished = CompletableDeferred<Unit>()
                    val observingCallbacks =
                        async(start = CoroutineStart.UNDISPATCHED) {
                            workerStage("$stage-callbacks") { observeFrameworkCallbacks(manager, next, handler, queriesFinished) }
                        }
                    val network = workerStage("$stage-queries") { observeFramework(manager, next) }
                    queriesFinished.complete(Unit)
                    val callbacks = observingCallbacks.await()
                    // Broadcasts arrive on the handler while the collector
                    // runs the independent PackageManager probes in this phase.
                    val packagesFinished = CompletableDeferred<Unit>()
                    val pending =
                        async(start = CoroutineStart.UNDISPATCHED) {
                            workerStage("$stage-pending-intents") {
                                observeFrameworkPendingIntents(context, manager, handler, packagesFinished, phase)
                            }
                        }
                    val packages = workerStage("$stage-packages") { observeFrameworkPackages(context, next, stage) }
                    packagesFinished.complete(Unit)
                    network.copy(callbacks = callbacks, pendingIntents = pending.await(), packageVisibility = packages)
                }
        }
        workerStage("${task.session}-framework-finished") {
            core.frameworkWorkerStep(task, BuildConfig.HOOK_SOURCE_SHA256, CoreFrameworkPhase.FINISHED, previous)
        }
    } finally {
        callbackThread.quitSafely()
    }
}

@Suppress("DEPRECATION") // getAllNetworks remains a supported detection surface.
private fun observeFramework(
    manager: ConnectivityManager,
    task: CoreFrameworkTask,
): CoreFrameworkObservation {
    val vpn = Network.fromNetworkHandle(task.vpnHandle.toLong())
    val ordinary = Network.fromNetworkHandle(task.ordinaryHandle.toLong())
    // Each field retains its own failure. Null is a successful platform response, not an exception.
    val networks = runCatching { manager.allNetworks.map { it.networkHandle.toULong() }.also { require(it.size <= 256) } }
    val capabilities = runCatching { manager.getNetworkCapabilities(vpn) }
    val properties = runCatching { manager.getLinkProperties(vpn) }
    val ordinaryCapabilities = runCatching { manager.getNetworkCapabilities(ordinary) }
    val ordinaryProperties = runCatching { manager.getLinkProperties(ordinary) }
    val legacy = observeLegacyFramework(manager, task)
    return CoreFrameworkObservation(
        networks.fold({ CoreHandlesSample.Value(it) }, { CoreHandlesSample.Error(CoreProbeError.Unsupported) }),
        runCatching { manager.networkForType(ConnectivityManager.TYPE_VPN) }.handleSample(),
        capabilities.capabilitySample(),
        properties.linkSample(task),
        ordinaryCapabilities.capabilitySample(),
        ordinaryProperties.linkSample(task),
        ordinaryCapabilities.hashSample(),
        ordinaryProperties.hashSample(),
        observeActiveNetwork(manager, task),
        legacy.typeWindow,
        legacy.enumerationWindow,
        legacy.type,
        legacy.enumeration,
        legacy.ordinary,
        emptyList(),
        emptyList(),
        emptyList(),
    )
}

// Keep the same small projection for synchronous replies and pushed objects.
// Only the issued route markers cross the process boundary, never the route table.
internal fun NetworkCapabilities.fixtureFields() =
    CoreCapabilityFields(
        hasTransport(NetworkCapabilities.TRANSPORT_VPN),
        hasTransport(NetworkCapabilities.TRANSPORT_WIFI),
        hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN),
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && transportInfo?.javaClass?.name == "android.net.VpnTransportInfo",
    )

internal fun LinkProperties.fixtureFields(task: CoreFrameworkTask): CoreLinkFields {
    val paths = routes
    return CoreLinkFields(
        interfaceName,
        paths.any { it.`interface` == task.vpnMarker },
        paths.any { it.`interface` == task.ordinaryMarker },
    )
}

private fun Result<NetworkCapabilities?>.capabilitySample(): CoreCapabilitySample =
    mapCatching { it?.fixtureFields() }.fold(
        { CoreCapabilitySample.Value(it) },
        { CoreCapabilitySample.Error(CoreProbeError.Unsupported) },
    )

private fun Result<LinkProperties?>.linkSample(task: CoreFrameworkTask): CoreLinkSample =
    mapCatching { it?.fixtureFields(task) }.fold(
        { CoreLinkSample.Value(it) },
        { CoreLinkSample.Error(CoreProbeError.Unsupported) },
    )

private fun Result<Parcelable?>.hashSample(): CoreTextSample =
    mapCatching { requireNotNull(it).frameworkHash() }.fold(
        { CoreTextSample.Value(it) },
        { CoreTextSample.Error(CoreProbeError.Unsupported) },
    )

private fun Result<Network?>.handleSample(): CoreOptionalHandleSample =
    fold(
        { CoreOptionalHandleSample.Value(it?.networkHandle?.toULong()) },
        { CoreOptionalHandleSample.Error(CoreProbeError.Unsupported) },
    )

@Suppress("DEPRECATION")
private fun observeActiveNetwork(
    manager: ConnectivityManager,
    task: CoreFrameworkTask,
): CoreActiveNetworkObservation {
    val start = SystemClock.elapsedRealtimeNanos()
    val active = runCatching { manager.activeNetwork }
    val finish = SystemClock.elapsedRealtimeNanos()
    val capabilities = active.mapCatching { manager.getNetworkCapabilities(requireNotNull(it)) }
    val info = runCatching { manager.activeNetworkInfo?.legacyObservation(task.vpnMarker) }
    return CoreActiveNetworkObservation(
        CoreLegacyCallWindow(start.toULong(), finish.toULong()),
        active.handleSample(),
        capabilities.capabilitySample(),
        info.infoSample(),
    )
}

private data class LegacyFrameworkSamples(
    val typeWindow: CoreLegacyCallWindow,
    val enumerationWindow: CoreLegacyCallWindow,
    val type: CoreLegacyInfoSample,
    val enumeration: CoreLegacyInfosSample,
    val ordinary: CoreLegacyOrdinarySample,
)

@Suppress("DEPRECATION")
private fun observeLegacyFramework(
    manager: ConnectivityManager,
    task: CoreFrameworkTask,
): LegacyFrameworkSamples {
    val legacyTypeStarted = SystemClock.elapsedRealtimeNanos()
    val legacyType = runCatching { manager.getNetworkInfo(ConnectivityManager.TYPE_VPN)?.legacyObservation(task.vpnMarker) }
    val legacyTypeFinished = SystemClock.elapsedRealtimeNanos()
    val legacyEnumerationStarted = SystemClock.elapsedRealtimeNanos()
    val legacyEnumeration = runCatching { manager.allNetworkInfo.toList().also { require(it.size <= 256) } }
    val legacyEnumerationFinished = SystemClock.elapsedRealtimeNanos()
    val legacyInfos = legacyEnumeration.mapCatching { infos -> infos.map { it.legacyObservation(task.vpnMarker) } }
    val legacyOrdinary = legacyEnumeration.mapCatching { infos -> legacyOrdinaryInfo(infos.map(::legacyInfoFields), task.ordinaryMarker) }
    return LegacyFrameworkSamples(
        CoreLegacyCallWindow(legacyTypeStarted.toULong(), legacyTypeFinished.toULong()),
        CoreLegacyCallWindow(legacyEnumerationStarted.toULong(), legacyEnumerationFinished.toULong()),
        legacyType.infoSample(),
        legacyInfos.fold({ CoreLegacyInfosSample.Value(it) }, { CoreLegacyInfosSample.Error(CoreProbeError.Unsupported) }),
        legacyOrdinary.fold({
            CoreLegacyOrdinarySample.Value(CoreLegacyOrdinary(it.count.toUInt(), it.sha256, it.fixturePresent))
        }, { CoreLegacyOrdinarySample.Error(CoreProbeError.Unsupported) }),
    )
}

private fun Result<CoreLegacyNetworkInfo?>.infoSample() =
    fold({ CoreLegacyInfoSample.Value(it) }, { CoreLegacyInfoSample.Error(CoreProbeError.Unsupported) })

private fun Parcelable.frameworkHash(): String {
    val parcel = Parcel.obtain()
    return try {
        writeToParcel(parcel, 0)
        MessageDigest.getInstance("SHA-256").digest(parcel.marshall()).joinToString("") { "%02x".format(it) }
    } finally {
        parcel.recycle()
    }
}

@Suppress("DEPRECATION")
private fun NetworkInfo.legacyObservation(marker: String) = CoreLegacyNetworkInfo(type, state.name, detailedState.name, extraInfo == marker)
