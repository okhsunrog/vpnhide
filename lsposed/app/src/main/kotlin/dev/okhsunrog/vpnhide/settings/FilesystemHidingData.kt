package dev.okhsunrog.vpnhide.settings

import dev.okhsunrog.vpnhide.NativeBackendId
import uniffi.vpnhide_core_ffi.CoreNativeFilesystemSetup

internal enum class FilesystemHidingStatus {
    Unavailable,
    Unknown,
    Disabled,
    Active,
    PendingEnable,
    PendingDisable,
    HookSetupError,
}

internal data class FilesystemHidingState(
    val status: FilesystemHidingStatus,
    val backend: NativeBackendId? = null,
    val errorDetail: String? = null,
) {
    val nativeBackendInstalled: Boolean
        get() = status != FilesystemHidingStatus.Unavailable
}

/** Core owns backend choice and runtime setup. Drafts do not reconstruct it. */
internal fun resolveFilesystemHidingState(snapshot: dev.okhsunrog.vpnhide.NativeStatusSnapshot): FilesystemHidingState {
    val model = snapshot.model
    val backend = model?.displayed?.backend
    if (!snapshot.current) return FilesystemHidingState(FilesystemHidingStatus.Unknown, backend)
    val status =
        when (model?.filesystem) {
            CoreNativeFilesystemSetup.UNAVAILABLE -> FilesystemHidingStatus.Unavailable
            CoreNativeFilesystemSetup.DISABLED -> FilesystemHidingStatus.Disabled
            CoreNativeFilesystemSetup.ENABLED -> FilesystemHidingStatus.Active
            CoreNativeFilesystemSetup.PENDING_ENABLE -> FilesystemHidingStatus.PendingEnable
            CoreNativeFilesystemSetup.PENDING_DISABLE -> FilesystemHidingStatus.PendingDisable
            CoreNativeFilesystemSetup.SETUP_ERROR -> FilesystemHidingStatus.HookSetupError
            null, CoreNativeFilesystemSetup.UNKNOWN -> FilesystemHidingStatus.Unknown
        }
    return FilesystemHidingState(status, backend, model?.observationError)
}
