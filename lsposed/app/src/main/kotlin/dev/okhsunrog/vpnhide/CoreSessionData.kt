package dev.okhsunrog.vpnhide

import uniffi.vpnhide_core_ffi.CoreApplyState
import uniffi.vpnhide_core_ffi.CorePortsRuntime
import uniffi.vpnhide_core_ffi.CoreRecoveryAccess
import java.security.SecureRandom

/** The canonical config as core reports it. */
internal sealed interface RootCanonicalRead {
    data class Available(
        val config: CanonicalConfig,
    ) : RootCanonicalRead

    data object Missing : RootCanonicalRead

    data object Invalid : RootCanonicalRead

    data object Unavailable : RootCanonicalRead
}

/** What the root core holds, as the app's coordinator consumes it. */
internal data class CoreStateView(
    val epoch: Long,
    val configRevision: Long,
    val canonical: RootCanonicalRead,
    val operationsInFlight: List<Long>,
    /** A core logcat recording holds debug logging on: core keeps `debug` true meanwhile. */
    val debugLease: Boolean = false,
    val revision: Long = 0,
    val activeCaptures: Int = 0,
    val nativePolicy: CoreApplyState = CoreApplyState.Unknown,
    val portsRuntime: CorePortsRuntime = CorePortsRuntime(CoreApplyState.Unknown, CoreApplyState.Unknown),
    val recovery: CoreRecoveryAccess? = null,
    val startupError: String? = null,
    val storageFault: String? = null,
    val heldResources: Set<ConfigPhase> = emptySet(),
    val mutationHeld: Boolean = false,
    val canSave: Boolean = false,
    val zygiskLifecycle: uniffi.vpnhide_core_ffi.CoreZygiskLifecycle? = null,
    val zygiskRevocation: uniffi.vpnhide_core_ffi.CoreZygiskRevocationStatus? = null,
    val autonomousDiagnostics: uniffi.vpnhide_core_ffi.CoreDiagnosticRun? = null,
    val autonomousAssessment: uniffi.vpnhide_core_ffi.CoreDiagnosticAssessment? = null,
    val nativeStatus: NativeStatusInfo? = null,
    val attachmentEvidence: uniffi.vpnhide_core_ffi.CoreAttachmentEvidence? = null,
    val maintenance: uniffi.vpnhide_core_ffi.CoreMaintenanceStatus? = null,
    val backendChoice: uniffi.vpnhide_core_ffi.CoreBackendChoiceStatus? = null,
    val coreBuild: String? = null,
)

/** A core operation receipt: phase outcomes as core executed them, and the settled result. */
internal data class CoreOperationRecord(
    val op: Long,
    val phases: Map<ConfigPhase, PhaseOutcome>,
    val settled: PhaseOutcome?,
)

internal sealed interface CoreReply {
    /** `state` / `operation` answered; [record] is null for an id core never admitted. */
    data class Observed(
        val state: CoreStateView?,
        val record: CoreOperationRecord? = null,
    ) : CoreReply

    /** Core admitted the edit and owns it; [record] is its receipt once settled (or still running). */
    data class Accepted(
        val op: Long,
        val record: CoreOperationRecord?,
        val state: CoreStateView?,
    ) : CoreReply

    /** Core refused the command before any phase ran. */
    data class Refused(
        val reason: uniffi.vpnhide_core_ffi.CoreSubmitRefusal,
    ) : CoreReply {
        val nativeCapacity: NativeCapacityRefusal?
            get() = (reason as? uniffi.vpnhide_core_ffi.CoreSubmitRefusal.NativeCapacityExceeded)?.report?.toCapacity()
    }

    /** The app and core speak different IPC protocol versions: update the lagging one. */
    data object ProtocolSkew : CoreReply

    /** Core socket not reachable (module missing, disabled or not started). */
    data object Unreachable : CoreReply

    /** The call may or may not have reached core: query the same op id, never resubmit. */
    data object Uncertain : CoreReply
}

/** Fresh, non-zero app-action and debug-lease identities; durable command IDs are allocated by core. */
internal object CoreOperationIds {
    private val random = SecureRandom()

    fun next(): Long {
        while (true) {
            val id = random.nextLong() and Long.MAX_VALUE
            if (id in 1 until Long.MAX_VALUE) return id
        }
    }
}

/** Effective debug is published by core, including recording leases and FullReset. */
internal fun corePublishedDebug(update: CoreSessionUpdate): Boolean? =
    if (!update.current) {
        null
    } else {
        when (val canonical = update.state?.canonical) {
            is RootCanonicalRead.Available -> canonical.config.debug
            RootCanonicalRead.Missing -> false
            else -> null
        }
    }

/** These are the live inputs consumed by the heavy root projection. Ignore
 * unrelated receipts and process samples when comparing two publications. */
internal fun CoreStateView.sameRootInputs(other: CoreStateView): Boolean {
    val a = nativeStatus
    val b = other.nativeStatus
    return canonical == other.canonical && portsRuntime == other.portsRuntime &&
        a?.boot == b?.boot && a?.observation == b?.observation &&
        a?.selected == b?.selected && a?.applied == b?.applied &&
        a?.observed == b?.observed && a?.legacyInstalled == b?.legacyInstalled
}
