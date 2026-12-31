package dev.okhsunrog.vpnhide.hook

import android.net.NetworkCapabilities
import dev.okhsunrog.vpnhide.LegacyOrdinaryInfo
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject

internal enum class FixturePhase { PREPARED, RAW, PROTECTED, REVOKED }

internal enum class FixtureTransaction {
    NETWORKS,
    NETWORK_FOR_TYPE,
    CAPABILITIES,
    PROPERTIES,
    LEGACY_TYPE,
    LEGACY_ENUM,
    ACTIVE_NETWORK,
    ACTIVE_INFO,
    CALLBACK,
    PENDING_INTENT,
    OTHER,
}

internal const val FRAMEWORK_FIXTURE_PROTOCOL = 8

internal data class FixtureWorker(
    val uid: Int,
    val pid: Int,
    val startTicks: Long,
)

internal data class FixtureObjects(
    val vpnNetId: Int,
    val ordinaryNetId: Int,
    val interfaceName: String,
    val mtu: Int,
    val ordinaryInterfaceName: String,
    val ordinaryMtu: Int,
    val vpnTransportInfo: Boolean,
    val packageVisibility: String?,
)

internal data class FixtureAuthority(
    val session: Long,
    val epoch: Long,
    val boot: String,
    val nonce: String,
    val hookHash: String,
    val worker: FixtureWorker,
    val expiry: Long,
    val generation: Int,
    val phase: FixturePhase,
    val objects: FixtureObjects,
) {
    fun permits(
        worker: FixtureWorker,
        boot: String,
        hash: String,
        now: Long,
    ): Boolean = this.worker == worker && this.boot == boot && hookHash == hash && now >= 0 && now < expiry && expiry - now <= 25_000
}

private val fixtureHex = Regex("[0-9a-f]{64}")
private val fixtureBoot = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")

private fun JsonObject.exact(keys: String) {
    require(this.keys == keys.split(' ').toSet())
}

private fun JsonObject.text(key: String): String = (getValue(key) as JsonPrimitive).also { require(it.isString) }.content

private fun JsonObject.number(key: String): Long =
    (getValue(key) as JsonPrimitive).also { require(!it.isString && Regex("[0-9]+").matches(it.content)) }.content.toLong()

private fun JsonObject.positiveInt(key: String): Int = number(key).also { require(it in 1..Int.MAX_VALUE) }.toInt()

/** Reuse parsing only. Each Binder caller still opens and validates the
 * current file and checks the lease independently. Keep one immutable pair
 * so concurrent readers cannot mix the text and a different phase. */
internal class FixtureAuthorityDecoder {
    @Volatile private var previous: Pair<String, FixtureAuthority>? = null

    fun decode(text: String): FixtureAuthority? {
        previous?.let { if (it.first == text) return it.second }
        return parseFixtureAuthority(text)?.also { previous = text to it }
    }
}

/** Only the fixed Core→system_server protocol is parsed here; verdicts remain in Rust. */
internal fun parseFixtureAuthority(bytes: String): FixtureAuthority? =
    runCatching {
        require(bytes.length in 1..4096)
        val root = Json.parseToJsonElement(bytes).jsonObject
        root.exact(
            "version session core_epoch boot_id nonce expected_hook_sha256 worker_uid worker_pid worker_start_ticks expires_boot_ms generation phase fixture",
        )
        require(root.number("version") == FRAMEWORK_FIXTURE_PROTOCOL.toLong())
        val phase = FixturePhase.valueOf(root.text("phase").uppercase())
        require(root.number("generation") == phase.ordinal.toLong())
        val fixture = root.getValue("fixture").jsonObject
        fixture.exact(
            "vpn_net_id ordinary_net_id interface_name mtu ordinary_interface_name ordinary_mtu vpn_transport_info package_visibility",
        )
        val objects =
            FixtureObjects(
                fixture.positiveInt("vpn_net_id"),
                fixture.positiveInt("ordinary_net_id"),
                fixture.text("interface_name"),
                fixture.positiveInt("mtu"),
                fixture.text("ordinary_interface_name"),
                fixture.positiveInt("ordinary_mtu"),
                (fixture.getValue("vpn_transport_info") as JsonPrimitive).also { require(!it.isString) }.boolean,
                fixture.getValue("package_visibility").takeUnless { it == JsonNull }?.let {
                    fixture.text("package_visibility").also { name ->
                        require(name.length in 3..128 && Regex("[a-zA-Z0-9_]+(\\.[a-zA-Z0-9_]+)+").matches(name))
                    }
                },
            )
        require(objects.vpnNetId > 65535 && objects.ordinaryNetId > 65535 && objects.vpnNetId != objects.ordinaryNetId)
        require(
            Regex("tun[0-9a-f]{12}").matches(objects.interfaceName) &&
                Regex("ipsec[a-zA-Z0-9]{0,10}").matches(objects.ordinaryInterfaceName),
        )
        require(objects.mtu <= 65535 && objects.ordinaryMtu <= 65535)
        FixtureAuthority(
            root.number("session"),
            root.number("core_epoch"),
            root.text("boot_id"),
            root.text("nonce"),
            root.text("expected_hook_sha256"),
            FixtureWorker(root.positiveInt("worker_uid"), root.positiveInt("worker_pid"), root.number("worker_start_ticks")),
            root.number("expires_boot_ms"),
            phase.ordinal,
            phase,
            objects,
        ).also {
            require(
                it.session > 0 && it.epoch > 0 && fixtureBoot.matches(it.boot) && fixtureHex.matches(it.nonce) &&
                    fixtureHex.matches(it.hookHash),
            )
            require(it.worker.uid >= 10000 && it.worker.pid > 1 && it.worker.startTicks > 0 && it.expiry > 0)
        }
    }.getOrNull()

internal data class FixtureInvocation(
    val authority: FixtureAuthority,
    val transaction: FixtureTransaction,
    val callback: FixtureCallbackRegistration? = null,
    val pendingIntent: FixturePendingRegistration? = null,
    val ordinaryAgent: Any? = null,
) {
    var ordinaryCoverCapabilities: NetworkCapabilities? = null
}

/** Nested untrusted Binder entries must clear the inherited RAW privilege. */
internal class FixtureInvocationScope {
    private val current = ThreadLocal<FixtureInvocation?>()

    fun get(): FixtureInvocation? = current.get()

    fun enter(next: FixtureInvocation?): FixtureInvocation? = current.get().also { current.set(next) }

    fun restore(previous: FixtureInvocation?) {
        current.set(previous)
    }
}

/** Reflection returns equal Method objects through distinct receiver subclasses. */
internal class FixtureDispatchRegistry {
    private val methods = mutableSetOf<java.lang.reflect.Method>()

    fun claim(method: java.lang.reflect.Method): Boolean = methods.add(method)
}

internal data class FixtureLegacyBaseline(
    val ordinary: LegacyOrdinaryInfo,
    val count: Int,
)

internal data class FixtureEvidenceSnapshot(
    val flags: Set<String>,
    val legacyBaseline: FixtureLegacyBaseline?,
    val legacyTypeCalls: Int,
    val legacyEnumerationCalls: Int,
    val legacyTypeStartedNs: Long,
    val legacyEnumerationStartedNs: Long,
    val activeNetwork: FixtureActiveNetworkEvidence,
    val callbacks: Map<FixtureCallbackRegistration, FixtureCallbackEvidence>,
    val pendingIntents: Map<FixturePendingRegistration, FixturePendingEvidence>,
    val packageVisibility: Map<FixturePackageQuery, Boolean>,
)

internal enum class FixtureCallbackRegistration { LISTEN, DEFAULT, REQUEST }

internal enum class FixturePendingRegistration { LISTEN, REQUEST }

internal enum class FixturePackageQuery(
    val methodName: String,
) {
    PACKAGE_INFO("getPackageInfo"),
    APPLICATION_INFO("getApplicationInfo"),
    INSTALLED_PACKAGES("getInstalledPackages"),
    INSTALLED_APPLICATIONS("getInstalledApplications"),
}

internal data class FixturePackageCall(
    val packageName: String,
    val protect: Boolean,
    val record: (filtered: Boolean) -> Unit,
)

internal data class FixturePendingEvidence(
    val ordinaryHandle: Long,
    val suppressed: Boolean = false,
    val coverHandle: Long? = null,
)

internal data class FixtureCallbackEvidence(
    val ordinaryHandle: Long,
    val availableHandled: Boolean = false,
    val lostHandled: Boolean = false,
)

internal data class FixtureActiveNetworkEvidence(
    val calls: Int = 0,
    val startedNs: Long = 0,
    val originalHandle: Long? = null,
    val replaced: Boolean = false,
)

/** Repeated invocations publish their own baseline even when a flag already exists. */
internal class FixtureEvidenceLedger {
    private val recorded = mutableSetOf<String>()
    val flags: Set<String> get() = recorded.toSet()
    private var legacyTypeStartedNs: Long = 0
    private var legacyEnumerationStartedNs: Long = 0
    var legacyTypeCalls: Int = 0
        private set
    var legacyEnumerationCalls: Int = 0
        private set
    var legacyBaseline: FixtureLegacyBaseline? = null
        private set
    var activeNetwork = FixtureActiveNetworkEvidence()
        private set
    private val callbacks = mutableMapOf<FixtureCallbackRegistration, FixtureCallbackEvidence>()
    private val pendingIntents = mutableMapOf<FixturePendingRegistration, FixturePendingEvidence>()
    private val packageVisibility = mutableMapOf<FixturePackageQuery, Boolean>()

    fun snapshot() =
        FixtureEvidenceSnapshot(
            flags,
            legacyBaseline,
            legacyTypeCalls,
            legacyEnumerationCalls,
            legacyTypeStartedNs,
            legacyEnumerationStartedNs,
            activeNetwork,
            callbacks.toMap(),
            pendingIntents.toMap(),
            packageVisibility.toMap(),
        )

    fun begin(
        kind: FixtureTransaction,
        bootNanos: Long,
    ) {
        require(bootNanos > 0)
        when (kind) {
            FixtureTransaction.ACTIVE_NETWORK -> {
                activeNetwork = FixtureActiveNetworkEvidence((activeNetwork.calls + 1).coerceAtMost(2), bootNanos)
            }

            FixtureTransaction.LEGACY_TYPE -> {
                legacyTypeStartedNs = bootNanos
                legacyTypeCalls = (legacyTypeCalls + 1).coerceAtMost(2)
                recorded.removeAll(setOf("legacy_type_source", "legacy_type_normalized"))
            }

            FixtureTransaction.LEGACY_ENUM -> {
                legacyEnumerationStartedNs = bootNanos
                legacyEnumerationCalls = (legacyEnumerationCalls + 1).coerceAtMost(2)
                recorded.removeAll(setOf("legacy_enumeration_source", "legacy_enumeration_normalized"))
                legacyBaseline = null
            }

            else -> {
                return
            }
        }
    }

    fun recordActiveSource(originalHandle: Long) {
        activeNetwork = activeNetwork.copy(originalHandle = originalHandle)
    }

    fun recordActiveReplacement() {
        if (activeNetwork.originalHandle != null) {
            activeNetwork = activeNetwork.copy(replaced = true)
        }
    }

    fun beginCallback(
        registration: FixtureCallbackRegistration,
        ordinaryHandle: Long,
    ): Boolean = callbacks.putIfAbsent(registration, FixtureCallbackEvidence(ordinaryHandle)) == null

    fun beginPendingIntent(
        registration: FixturePendingRegistration,
        ordinaryHandle: Long,
    ): Boolean = pendingIntents.putIfAbsent(registration, FixturePendingEvidence(ordinaryHandle)) == null

    fun recordPendingIntent(
        registration: FixturePendingRegistration,
        coverHandle: Long?,
    ) {
        val evidence = pendingIntents[registration] ?: return
        pendingIntents[registration] = evidence.copy(suppressed = coverHandle == null, coverHandle = coverHandle)
    }

    fun recordPackageSource(
        query: FixturePackageQuery,
        filtered: Boolean,
    ): Boolean = packageVisibility.put(query, filtered) != filtered

    fun recordCallback(
        registration: FixtureCallbackRegistration,
        lost: Boolean,
    ) {
        val evidence = callbacks[registration] ?: return
        callbacks[registration] = if (lost) evidence.copy(lostHandled = true) else evidence.copy(availableHandled = true)
    }

    fun record(
        flag: String,
        baseline: FixtureLegacyBaseline? = null,
    ): Boolean {
        val added = recorded.add(flag)
        if (baseline != null) legacyBaseline = baseline
        return added || baseline != null
    }
}
