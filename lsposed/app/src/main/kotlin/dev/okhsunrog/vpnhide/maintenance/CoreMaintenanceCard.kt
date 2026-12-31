package dev.okhsunrog.vpnhide.maintenance

import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.okhsunrog.vpnhide.CoreSessions
import dev.okhsunrog.vpnhide.R
import uniffi.vpnhide_core_ffi.CoreMaintenanceStage

/** Previously accepted Core operations still own recovery after an APK upgrade. */
@Composable
internal fun CoreMaintenanceCard() {
    val update by CoreSessions.updates.collectAsStateWithLifecycle()
    val stage = update.state?.maintenance?.stage ?: return
    when (stage.takeIf { update.current }) {
        CoreMaintenanceStage.PENDING_RESTART -> {
            Text(stringResource(R.string.core_maintenance_pending_restart))
        }

        CoreMaintenanceStage.VERIFIED -> {
            Text(stringResource(R.string.core_maintenance_verified))
        }

        CoreMaintenanceStage.FAILED_KNOWN -> {
            Text(stringResource(R.string.core_maintenance_failed))
        }

        CoreMaintenanceStage.UNKNOWN, null -> {
            Text(stringResource(R.string.core_maintenance_unknown))
        }

        else -> {
            Text(stringResource(R.string.core_maintenance_title))
            LinearProgressIndicator()
        }
    }
}

internal fun CoreMaintenanceStage?.installerAvailable(): Boolean =
    this == null || this == CoreMaintenanceStage.VERIFIED || this == CoreMaintenanceStage.FAILED_KNOWN
