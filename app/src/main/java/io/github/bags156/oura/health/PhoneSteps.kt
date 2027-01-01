package io.github.bags156.oura.health

import android.content.Context
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import io.github.bags156.oura.core.journalSetPhoneSteps
import io.github.bags156.oura.ring.RingLog
import java.time.Instant
import java.time.temporal.ChronoUnit
import org.json.JSONArray

/**
 * Your phone's own step counts (written to Health Connect by the phone's pedometer
 * app — Samsung Health, Google Fit, …) as an answer key for the ring's step
 * estimate. Read-only; this app's own step records are ignored. When several apps
 * write steps, the one with the most is used so nothing is double-counted.
 */
object PhoneSteps {
    val permission: String = HealthPermission.getReadPermission(StepsRecord::class)

    suspend fun granted(context: Context): Boolean = runCatching {
        permission in HealthConnectClient.getOrCreate(context).permissionController.getGrantedPermissions()
    }.getOrDefault(false)

    /** Read the last `days` days into hourly totals in the journal. Returns hours stored, or -1. */
    suspend fun sync(context: Context, journalPath: String, days: Long = 60): Int {
        if (!HealthConnectExporter.available(context) || !granted(context)) return -1
        val client = HealthConnectClient.getOrCreate(context)
        val end = Instant.now()
        val start = end.minus(days, ChronoUnit.DAYS)
        // origin → hour start → steps
        val byOrigin = HashMap<String, HashMap<Long, Double>>()
        var token: String? = null
        do {
            val resp = client.readRecords(
                ReadRecordsRequest(StepsRecord::class, TimeRangeFilter.between(start, end), pageToken = token),
            )
            for (r in resp.records) {
                val origin = r.metadata.dataOrigin.packageName
                if (origin == context.packageName) continue
                val hours = byOrigin.getOrPut(origin) { HashMap() }
                val s = r.startTime.epochSecond
                val e = maxOf(r.endTime.epochSecond, s + 1)
                var h = s - Math.floorMod(s, 3600L)
                while (h < e) {
                    val overlap = minOf(e, h + 3600) - maxOf(s, h)
                    if (overlap > 0) hours[h] = (hours[h] ?: 0.0) + r.count * overlap.toDouble() / (e - s)
                    h += 3600
                }
            }
            token = resp.pageToken
        } while (token != null)
        val best = byOrigin.maxByOrNull { it.value.values.sum() } ?: return 0
        val json = JSONArray()
        for ((h, v) in best.value.toSortedMap()) json.put(JSONArray().put(h).put(v))
        return runCatching { journalSetPhoneSteps(journalPath, json.toString()).toInt() }
            .onFailure { RingLog.d("health", "phone steps: ${it.message}") }
            .getOrDefault(-1)
            .also { RingLog.d("health", "phone steps from ${best.key}: $it hours") }
    }
}
