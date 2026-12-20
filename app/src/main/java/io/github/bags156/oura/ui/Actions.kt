package io.github.bags156.oura.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import io.github.bags156.oura.ble.RingScanner
import io.github.bags156.oura.core.HrPoint
import io.github.bags156.oura.core.WorkoutInput
import io.github.bags156.oura.core.journalAddMeasure
import io.github.bags156.oura.core.journalAddTag
import io.github.bags156.oura.core.journalDelete
import io.github.bags156.oura.core.journalDismiss
import io.github.bags156.oura.core.journalSaveWorkout
import io.github.bags156.oura.core.journalSetRestMode
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.ring.RingService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** UI actions that write the journal, then rebuild the view. */
object Actions {
    fun toast(context: Context, msg: String) = Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()

    fun syncNow(context: Context) {
        val prefs = Repository.prefs
        if (prefs.cloud) {
            when {
                prefs.demoMode -> toast(context, "Demo mode — sign in to your Oura account to see your data")
                !io.github.bags156.oura.data.OuraCloud.signedIn() -> toast(context, "Sign in to your Oura account first (Ring tab)")
                else -> Repository.syncCloudAsync(context)
            }
            return
        }
        if (Repository.prefs.demoMode) {
            toast(context, "Demo mode — pair your ring to sync real data")
            return
        }
        if (!Repository.vault.hasKey()) {
            toast(context, "Pair your ring first (Ring tab)")
            return
        }
        RingService.start(context, RingService.ACTION_SYNC)
    }

    private suspend fun journal(block: () -> Unit) = withContext(Dispatchers.IO) {
        runCatching(block)
        Repository.refresh()
    }

    suspend fun addTag(tag: String, note: String, unix: Long = System.currentTimeMillis() / 1000) =
        journal { journalAddTag(Repository.journalPath, unix, tag, note) }

    suspend fun deleteRow(table: String, id: Long) = journal { journalDelete(Repository.journalPath, table, id) }

    suspend fun setRestMode(on: Boolean) = journal { journalSetRestMode(Repository.journalPath, on) }

    /** Blood pressure (`bp`, value2 = diastolic), glucose or a lab result (`lab:<key>`). */
    suspend fun addMeasure(kind: String, value: Double, value2: Double? = null, unit: String = "", unix: Long = System.currentTimeMillis() / 1000, note: String = "") =
        journal { journalAddMeasure(Repository.measuresPath, unix, kind, value, value2, unit, note) }

    suspend fun deleteMeasure(id: Long) = journal { journalDelete(Repository.measuresPath, "measures", id) }

    suspend fun dismissDetected(key: String) = journal { journalDismiss(Repository.journalPath, key) }

    suspend fun confirmDetected(a: JSONObject, kind: String) = journal {
        journalSaveWorkout(
            Repository.journalPath,
            Repository.dbPath,
            WorkoutInput(
                id = 0,
                startUnix = a.optDouble("start_unix").toLong(),
                endUnix = a.optDouble("end_unix").toLong(),
                kind = kind,
                intensity = a.optString("intensity"),
                hr = emptyList<HrPoint>(),
                kcalOverride = a.optDouble("kcal").takeUnless { it.isNaN() },
                note = "",
                source = "detected",
            ),
        )
    }

    suspend fun saveManualWorkout(kind: String, startUnix: Long, minutes: Int, kcal: Double?) = journal {
        journalSaveWorkout(
            Repository.journalPath,
            Repository.dbPath,
            WorkoutInput(
                id = 0, startUnix = startUnix, endUnix = startUnix + minutes * 60L, kind = kind, intensity = "",
                hr = emptyList(), kcalOverride = kcal, note = "", source = "manual",
            ),
        )
    }

    fun isIgnoringBatteryOptimizations(context: Context): Boolean =
        context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)

    @android.annotation.SuppressLint("BatteryLife")
    fun requestIgnoreBatteryOptimizations(context: Context) {
        runCatching {
            context.startActivity(
                Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }
    }
}

/** Ask for Bluetooth (+ notification) permissions, then run [then] if granted. */
@Composable
fun rememberBluetoothGate(): (then: () -> Unit) -> Unit {
    val context = LocalContext.current
    val pending = remember { arrayOfNulls<() -> Unit>(1) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { _ ->
        if (RingScanner.hasPermissions(context)) pending[0]?.invoke()
        else Actions.toast(context, "Bluetooth permission is needed to talk to your ring")
        pending[0] = null
    }
    return remember {
        { then: () -> Unit ->
            if (RingScanner.hasPermissions(context)) {
                then()
            } else {
                pending[0] = then
                val perms = RingScanner.requiredPermissions().toMutableList()
                if (Build.VERSION.SDK_INT >= 33) perms += android.Manifest.permission.POST_NOTIFICATIONS
                launcher.launch(perms.toTypedArray())
            }
        }
    }
}
