package io.github.bags156.oura.health

import android.content.Context
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.BloodGlucoseRecord
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import io.github.bags156.oura.core.journalImportGlucose
import io.github.bags156.oura.ring.RingLog
import java.time.Instant
import java.time.temporal.ChronoUnit
import org.json.JSONArray

/**
 * Glucose readings from a glucose monitor's app (Dexcom, Libre, Stelo, Lingo, …)
 * through Health Connect. Read-only.
 */
object Glucose {
    val permission: String = HealthPermission.getReadPermission(BloodGlucoseRecord::class)

    suspend fun granted(context: Context): Boolean = runCatching {
        permission in HealthConnectClient.getOrCreate(context).permissionController.getGrantedPermissions()
    }.getOrDefault(false)

    /** Read the last `days` days into the journal. Returns readings stored, or -1. */
    suspend fun sync(context: Context, measuresPath: String, days: Long = 15): Int {
        if (!HealthConnectExporter.available(context) || !granted(context)) return -1
        val client = HealthConnectClient.getOrCreate(context)
        val end = Instant.now()
        val start = end.minus(days, ChronoUnit.DAYS)
        val json = JSONArray()
        var token: String? = null
        do {
            val resp = client.readRecords(
                ReadRecordsRequest(BloodGlucoseRecord::class, TimeRangeFilter.between(start, end), pageToken = token),
            )
            for (r in resp.records) {
                if (r.metadata.dataOrigin.packageName == context.packageName) continue
                json.put(JSONArray().put(r.time.epochSecond).put(r.level.inMilligramsPerDeciliter))
            }
            token = resp.pageToken
        } while (token != null)
        return runCatching { journalImportGlucose(measuresPath, json.toString()).toInt() }
            .onFailure { RingLog.d("health", "glucose: ${it.message}") }
            .getOrDefault(-1)
            .also { RingLog.d("health", "glucose: $it readings") }
    }
}
