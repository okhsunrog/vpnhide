package dev.okhsunrog.vpnhide

import dev.okhsunrog.vpnhide.diagnostics.AutonomousDiagnosticSnapshot
import dev.okhsunrog.vpnhide.generated.HookIds
import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import uniffi.vpnhide_core_ffi.CoreAssessmentPhase
import uniffi.vpnhide_core_ffi.CoreCheckOutcome
import uniffi.vpnhide_core_ffi.CoreDeliveryId
import uniffi.vpnhide_core_ffi.CoreNativeAttemptDisposition
import uniffi.vpnhide_core_ffi.CoreNativeAttemptView
import uniffi.vpnhide_core_ffi.CoreNativeDeliveryDetail
import uniffi.vpnhide_core_ffi.CoreNativeDeliveryView
import uniffi.vpnhide_core_ffi.CoreNativeFilesystemSetup
import uniffi.vpnhide_core_ffi.CoreNativeImplementation
import uniffi.vpnhide_core_ffi.CoreNativeImplementationSource
import uniffi.vpnhide_core_ffi.CoreNativeReadModel
import uniffi.vpnhide_core_ffi.CoreNativeRuntimeStatus
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth
import uniffi.vpnhide_core_ffi.CoreObservationFreshness
import uniffi.vpnhide_core_ffi.CoreRequiredCheck
import java.util.Locale

/** Only the debug JSON uses lower-case strings. UI consumers keep the generated enums. */
internal abstract class StatusSerializer<T : Enum<T>>(
    values: List<T>,
) : KSerializer<T> {
    private val byName = values.associateBy { it.name.lowercase(Locale.ROOT) }
    override val descriptor = PrimitiveSerialDescriptor(values.first().declaringJavaClass.name, PrimitiveKind.STRING)

    override fun serialize(
        encoder: Encoder,
        value: T,
    ) = encoder.encodeString(value.name.lowercase(Locale.ROOT))

    override fun deserialize(decoder: Decoder): T = byName[decoder.decodeString()] ?: throw SerializationException("Unknown status")
}

private object SourceSerializer : StatusSerializer<CoreNativeImplementationSource>(CoreNativeImplementationSource.entries)

private object AttemptSerializer : StatusSerializer<CoreNativeAttemptDisposition>(CoreNativeAttemptDisposition.entries)

private object SetupSerializer : StatusSerializer<CoreNativeSetupHealth>(CoreNativeSetupHealth.entries)

private object FilesystemSerializer : StatusSerializer<CoreNativeFilesystemSetup>(CoreNativeFilesystemSetup.entries)

private object ObservationSerializer : StatusSerializer<CoreObservationFreshness>(CoreObservationFreshness.entries)

/** Core data copied out of mutable transport records; Kotlin does not classify it. */
@Serializable
internal data class NativeImplementationInfo(
    val backend: NativeBackendId,
    @Serializable(with = SourceSerializer::class) val source: CoreNativeImplementationSource,
    val manifestSha256: String?,
    val sourceCommit: String?,
    val payloadSha256: String?,
)

@Serializable
internal data class NativeRuntimeInfo(
    val backend: NativeBackendId,
    val kernelVersion: Long,
    val installedHooks: Long,
    val statusError: Long,
)

@Serializable
internal data class NativeAttemptInfo(
    val bootId: String,
    val configRevision: Long,
    val operation: Long?,
    val implementation: NativeImplementationInfo?,
    @Serializable(with = AttemptSerializer::class) val disposition: CoreNativeAttemptDisposition,
)

@Serializable
internal sealed interface NativeDeliveryId {
    @Serializable
    @SerialName("direct")
    data class Direct(
        val sequence: Long,
    ) : NativeDeliveryId

    @Serializable
    @SerialName("command")
    data class Command(
        val operation: Long,
    ) : NativeDeliveryId
}

@Serializable
internal sealed interface NativeDeliveryDetail {
    @Serializable
    @SerialName("capacity")
    data class Capacity(
        val report: NativeCapacityRefusal,
    ) : NativeDeliveryDetail

    @Serializable
    @SerialName("message")
    data class Message(
        val text: String,
    ) : NativeDeliveryDetail
}

@Serializable
internal data class NativeDeliveryInfo(
    val backend: NativeBackendId?,
    val id: NativeDeliveryId,
    val configRevision: Long,
    val result: PolicyDeliveryInfo,
    val wireSha256: String?,
    val detail: NativeDeliveryDetail? = null,
)

@Serializable
@OptIn(ExperimentalSerializationApi::class)
internal data class NativeStatusInfo(
    val boot: NativeBootStatus?,
    val selected: NativeImplementationInfo?,
    val applied: NativeBackendId?,
    val observed: NativeBackendId?,
    val displayed: NativeImplementationInfo?,
    @Serializable(with = ObservationSerializer::class) val observation: CoreObservationFreshness,
    val runtime: NativeRuntimeInfo?,
    val observationError: String?,
    val attempts: List<NativeAttemptInfo>,
    val delivery: NativeDeliveryInfo?,
    val requiredHooks: Long?,
    val installedHooks: Long?,
    val missingHooks: Long?,
    @Serializable(with = SetupSerializer::class) val setup: CoreNativeSetupHealth,
    @Serializable(with = FilesystemSerializer::class) val filesystem: CoreNativeFilesystemSetup,
    val legacyInstalled: List<NativeBackendId>,
    @EncodeDefault(EncodeDefault.Mode.NEVER) val kpmObservationError: String? = null,
)

@Serializable
internal data class NativeStatusSnapshot(
    val current: Boolean,
    val epoch: Long?,
    val sourceSequence: Long,
    val connectionGeneration: Long,
    val configRevision: Long?,
    val model: NativeStatusInfo?,
)

/** Only the card presentation changes. Keep the actual hook mask and setup status for support. */
internal fun AutonomousDiagnosticSnapshot.hideCoveredBindWarning(): Boolean {
    val native = sources.core.state?.nativeStatus ?: return false
    if (!current || assessment?.phase != CoreAssessmentPhase.FINISHED) return false
    if (native.setup != CoreNativeSetupHealth.PARTIAL_HOOKS || native.applied != NativeBackendId.Kpm) return false
    if (native.missingHooks != HookIds.Hook.SOCKET_BIND_INTERFACE.bit) return false
    val binding = assessment.checks.singleOrNull { it.check == CoreRequiredCheck.BIND_TO_DEVICE } ?: return false
    return binding.outcome == CoreCheckOutcome.Proven && binding.androidAccessDenied
}

/** A path filter scheduled for the next boot has a known remedy. Other gaps still need their own warning. */
internal fun NativeStatusInfo.onlyPathHookPending(): Boolean =
    setup == CoreNativeSetupHealth.PARTIAL_HOOKS &&
        filesystem == CoreNativeFilesystemSetup.PENDING_ENABLE &&
        missingHooks == HookIds.Hook.FILESYSTEM_IFACE_PATHS.bit

/** Show suggestions only for a current failure of this selected recipient. */
internal fun NativeStatusSnapshot.deliveryCapacity(): NativeCapacityRefusal? {
    if (!current || model?.setup != CoreNativeSetupHealth.DELIVERY_FAILED) return null
    return (model.delivery?.detail as? NativeDeliveryDetail.Capacity)?.report
}

internal fun CoreSessionUpdate.nativeStatusSnapshot(): NativeStatusSnapshot =
    NativeStatusSnapshot(
        current && state?.nativeStatus != null,
        state?.epoch,
        sequence,
        connectionGeneration,
        state?.configRevision,
        state?.nativeStatus,
    )

private fun CoreNativeImplementation.toInfo() =
    NativeImplementationInfo(backend.toBackend(), source, manifestSha256, sourceCommit, payloadSha256)

private fun CoreNativeRuntimeStatus.toInfo() =
    NativeRuntimeInfo(backend.toBackend(), kernelVersion.toLong(), installedHooks.toLong(), statusError.toLong())

private fun CoreNativeAttemptView.toInfo() =
    NativeAttemptInfo(bootId, configRevision.toLong(), operation?.toLong(), implementation?.toInfo(), disposition)

private fun CoreNativeDeliveryView.toInfo(result: PolicyDeliveryInfo) =
    NativeDeliveryInfo(
        backend?.toBackend(),
        when (val key = id) {
            is CoreDeliveryId.Direct -> NativeDeliveryId.Direct(key.sequence.toLong())
            is CoreDeliveryId.Command -> NativeDeliveryId.Command(key.operation.toLong())
        },
        configRevision.toLong(),
        result,
        wireSha256,
        when (val value = detail) {
            is CoreNativeDeliveryDetail.Capacity -> NativeDeliveryDetail.Capacity(value.report.toCapacity())
            is CoreNativeDeliveryDetail.Message -> NativeDeliveryDetail.Message(value.text)
            null -> null
        },
    )

internal fun CoreNativeReadModel.toNativeStatusInfo(): NativeStatusInfo =
    NativeStatusInfo(
        boot?.toBootStatus(),
        selected?.toInfo(),
        applied?.toBackend(),
        observed?.toBackend(),
        displayed?.toInfo(),
        observation,
        runtime?.toInfo(),
        observationError,
        attempts.map { it.toInfo() },
        delivery?.toInfo(policy.toPolicyDeliveryInfo()),
        requiredHooks?.toLong(),
        installedHooks?.toLong(),
        missingHooks?.toLong(),
        setup,
        filesystem,
        legacyInstalled.map { it.toBackend() },
        kpmObservationError,
    )
