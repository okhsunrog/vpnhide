package dev.okhsunrog.vpnhide

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.okhsunrog.vpnhide.diagnostics.AutonomousDiagnosticSnapshot
import dev.okhsunrog.vpnhide.ui.components.EnhancedCard
import uniffi.vpnhide_core_ffi.CoreNativeImplementationSource
import uniffi.vpnhide_core_ffi.CoreNativeSetupHealth as Setup

/** Wording only. Setup readiness never replaces Core's independent diagnostic result. */
@Composable
internal fun NativeCoreStatusCard(
    diagnostics: AutonomousDiagnosticSnapshot,
    showRebootHint: Boolean = true,
) {
    val snapshot = diagnostics.sources.core.nativeStatusSnapshot()
    val model = snapshot.model
    val backend = model?.displayed?.backend
    val current = snapshot.current
    val omitPartial = current && (diagnostics.hideCoveredBindWarning() || model?.onlyPathHookPending() == true)
    val status = model?.setup?.takeIf { current && !omitPartial }
    val reboot =
        showRebootHint && current && (omitPartial || status == Setup.SETUP_READY) &&
            model?.filesystem?.showPathReboot(diagnostics.assessment?.takeIf { diagnostics.current }) == true
    val color =
        when (status) {
            Setup.RUNTIME_CONFLICT, Setup.DELIVERY_FAILED, Setup.BACKEND_ERROR -> {
                StatusColors
                    .errorContainer()
            }

            Setup.PARTIAL_HOOKS, Setup.KPM_MANAGEMENT_UNAVAILABLE -> {
                StatusColors.warningContainer()
            }

            else -> {
                StatusColors.neutralContainer()
            }
        }
    EnhancedCard(modifier = Modifier.fillMaxWidth(), color = color) {
        Column(Modifier.padding(16.dp)) {
            Text(
                stringResource(R.string.dashboard_native_backend),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Bold,
            )
            if (backend != null) Text(stringResource(nativeBackendNameResource(backend)), style = MaterialTheme.typography.bodyLarge)
            if (reboot) {
                Text(stringResource(R.string.settings_filesystem_hiding_saved), style = MaterialTheme.typography.bodyMedium)
            } else if (!omitPartial) {
                val capacity = snapshot.deliveryCapacity()
                val message =
                    if (capacity == null) {
                        stringResource(nativeSetupResource(status, backend))
                    } else {
                        stringResource(
                            R.string.native_status_capacity,
                            capacity.total,
                            capacity.capacity,
                            capacity.overflow,
                            capacity.packageList(LocalResources.current),
                        )
                    }
                Text(message, style = MaterialTheme.typography.bodyMedium)
            }
            if (status == Setup.WAITING_FOR_PACKAGES) {
                Text(stringResource(R.string.native_status_waiting_for_packages_detail), style = MaterialTheme.typography.bodySmall)
            } else if (current && model?.kpmObservationError != null && status != Setup.KPM_INVENTORY_UNAVAILABLE) {
                Text(stringResource(R.string.native_status_kpm_unavailable), style = MaterialTheme.typography.bodySmall)
            }
            val source = if (current) nativeSourceResource(model?.displayed?.source) else null
            if (source != null) {
                Spacer(Modifier.height(4.dp))
                Text(stringResource(source), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

internal fun nativeBackendNameResource(id: NativeBackendId): Int =
    when (id) {
        NativeBackendId.Kmod -> R.string.dashboard_backend_kmod
        NativeBackendId.Builtin -> R.string.dashboard_backend_builtin
        NativeBackendId.Kpm -> R.string.dashboard_backend_kpm
        NativeBackendId.Zygisk -> R.string.dashboard_backend_zygisk
    }

internal fun nativeSetupResource(
    status: Setup?,
    backend: NativeBackendId? = null,
): Int =
    when (status) {
        null, Setup.UNAVAILABLE -> R.string.native_status_unavailable
        Setup.NO_SELECTION -> R.string.native_status_no_selection
        Setup.WAITING_FOR_PACKAGES -> R.string.native_status_waiting_for_packages
        Setup.ZYGISK_UNCONFIRMED -> R.string.native_status_zygisk_unconfirmed
        Setup.KPM_INVENTORY_UNAVAILABLE -> R.string.native_status_kpm_unavailable
        Setup.KPM_MANAGEMENT_UNAVAILABLE -> R.string.native_status_kpm_management_unavailable
        Setup.AWAITING_RUNTIME -> R.string.native_status_awaiting_runtime
        Setup.RUNTIME_CONFLICT -> R.string.native_status_conflict
        Setup.DELIVERY_PENDING -> R.string.native_status_pending
        Setup.DELIVERY_FAILED, Setup.BACKEND_ERROR -> R.string.native_status_failed
        Setup.DELIVERY_UNKNOWN, Setup.POLICY_UNKNOWN -> R.string.native_status_unknown
        Setup.PARTIAL_HOOKS -> R.string.native_status_partial
        Setup.SETUP_READY -> if (backend == NativeBackendId.Zygisk) R.string.native_status_zygisk_ready else R.string.native_status_ready
    }

private fun nativeSourceResource(source: CoreNativeImplementationSource?): Int? =
    when (source) {
        CoreNativeImplementationSource.BUNDLED -> R.string.native_status_bundled
        CoreNativeImplementationSource.BUILTIN -> R.string.native_status_builtin
        CoreNativeImplementationSource.LEGACY -> R.string.native_status_legacy
        null, CoreNativeImplementationSource.UNKNOWN -> null
    }
