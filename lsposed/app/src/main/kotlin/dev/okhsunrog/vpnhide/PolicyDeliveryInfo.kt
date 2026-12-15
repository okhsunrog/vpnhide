package dev.okhsunrog.vpnhide

import kotlinx.serialization.Serializable
import uniffi.vpnhide_core_ffi.CoreApplyState
import uniffi.vpnhide_core_ffi.CorePortsRuntime

/** Stable JSON at the export boundary. Domain consumers use CoreApplyState directly. */
@Serializable
data class PolicyDeliveryInfo(
    val state: String,
    val reason: String? = null,
    val restart: String? = null,
)

internal fun policyDeliveryInfo(
    native: CoreApplyState?,
    ports: CorePortsRuntime?,
): Map<String, PolicyDeliveryInfo> =
    buildMap {
        native?.let { put("native", it.toPolicyDeliveryInfo()) }
        ports?.let {
            put("ports_ipv4", it.ipv4.toPolicyDeliveryInfo())
            put("ports_ipv6", it.ipv6.toPolicyDeliveryInfo())
        }
    }

internal fun CoreApplyState.toPolicyDeliveryInfo(): PolicyDeliveryInfo =
    when (this) {
        CoreApplyState.Unknown -> PolicyDeliveryInfo("unknown")
        CoreApplyState.Applying -> PolicyDeliveryInfo("applying")
        CoreApplyState.Applied -> PolicyDeliveryInfo("applied")
        is CoreApplyState.RestartRequired -> PolicyDeliveryInfo("restart_required", restart = scope.name.lowercase())
        is CoreApplyState.Unavailable -> PolicyDeliveryInfo("unavailable", reason = reason.name.lowercase())
        is CoreApplyState.Failed -> PolicyDeliveryInfo("failed", reason = reason.name.lowercase())
        is CoreApplyState.Uncertain -> PolicyDeliveryInfo("uncertain", reason = reason.name.lowercase())
    }
