package io.github.bags156.oura.health

import android.content.Context
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ActiveCaloriesBurnedRecord
import androidx.health.connect.client.records.DistanceRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.HeartRateRecord
import androidx.health.connect.client.records.HeartRateVariabilityRmssdRecord
import androidx.health.connect.client.records.OxygenSaturationRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.RespiratoryRateRecord
import androidx.health.connect.client.records.RestingHeartRateRecord
import androidx.health.connect.client.records.SleepSessionRecord
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.Vo2MaxRecord
import androidx.health.connect.client.records.metadata.Device
import androidx.health.connect.client.records.metadata.Metadata
import androidx.health.connect.client.units.Energy
import androidx.health.connect.client.units.Length
import androidx.health.connect.client.units.Percentage
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import io.github.bags156.oura.ring.RingLog
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.reflect.KClass

/**
 * Writes ring data to Health Connect so other apps (Google Fit, Samsung Health, …)
 * can use it. Records carry stable client ids, so re-exporting updates in place.
 */
object HealthConnectExporter {
    private val TYPES: List<KClass<out Record>> = listOf(
        SleepSessionRecord::class,
        HeartRateRecord::class,
        RestingHeartRateRecord::class,
        HeartRateVariabilityRmssdRecord::class,
        StepsRecord::class,
        ActiveCaloriesBurnedRecord::class,
        DistanceRecord::class,
        OxygenSaturationRecord::class,
        RespiratoryRateRecord::class,
        ExerciseSessionRecord::class,
        Vo2MaxRecord::class,
    )

    val permissions: Set<String> = TYPES.map { HealthPermission.getWritePermission(it) }.toSet()

    private val device = Device(type = Device.TYPE_RING, manufacturer = "Oura", model = "Ring 5")

    fun available(context: Context): Boolean =
        HealthConnectClient.getSdkStatus(context) == HealthConnectClient.SDK_AVAILABLE

    suspend fun granted(context: Context): Set<String> =
        if (!available(context)) emptySet()
        else HealthConnectClient.getOrCreate(context).permissionController.getGrantedPermissions()

    private fun meta(id: String, version: Long) =
        Metadata.autoRecorded(clientRecordId = "ouraring:$id", clientRecordVersion = version, device = device)

    private fun offset(t: Instant): ZoneOffset = ZoneId.systemDefault().rules.getOffset(t)

    private fun inst(unix: Double): Instant = Instant.ofEpochMilli((unix * 1000).toLong())

    /** Export the last [days] days. Returns how many records were written. */
    suspend fun export(context: Context, days: Int = 14): Int {
        if (!available(context) || Repository.prefs.demoMode) return 0
        val client = HealthConnectClient.getOrCreate(context)
        val granted = client.permissionController.getGrantedPermissions()
        fun allowed(k: KClass<out Record>) = HealthPermission.getWritePermission(k) in granted
        val view = Repository.view.value ?: return 0
        val version = System.currentTimeMillis() / 1000
        val out = mutableListOf<Record>()
        for (day in view.days.take(days)) {
            runCatching { addDay(day, version, ::allowed, out) }
                .onFailure { RingLog.d("health", "skipped ${day.ymd}: ${it.message}") }
        }
        view.fitness.num("vo2max")?.let { vo2 ->
            if (allowed(Vo2MaxRecord::class)) {
                val t = Instant.now()
                val ymd = LocalDate.now().toString()
                out += Vo2MaxRecord(
                    time = t,
                    zoneOffset = offset(t),
                    vo2MillilitersPerMinuteKilogram = vo2,
                    measurementMethod = Vo2MaxRecord.MEASUREMENT_METHOD_OTHER,
                    metadata = meta("vo2max:$ymd", version),
                )
            }
        }
        for (chunk in out.chunked(400)) client.insertRecords(chunk)
        Repository.prefs.lastHealthExportUnix = version
        RingLog.d("health", "exported ${out.size} records")
        return out.size
    }

    private fun addDay(day: DayView, version: Long, allowed: (KClass<out Record>) -> Boolean, out: MutableList<Record>) {
        val zone = ZoneId.systemDefault()
        day.sleep?.let { s ->
            val start = s.startUnix ?: return@let
            val end = s.endUnix ?: return@let
            val st = inst(start)
            val en = inst(end)
            val key = "sleep:${start.toLong()}"
            if (allowed(SleepSessionRecord::class)) {
                val stages = mutableListOf<SleepSessionRecord.Stage>()
                var runStart = 0
                val codes = s.stages5
                for (i in 1..codes.size) {
                    if (i == codes.size || codes[i] != codes[runStart]) {
                        val type = when (codes[runStart]) {
                            1 -> SleepSessionRecord.STAGE_TYPE_DEEP
                            2 -> SleepSessionRecord.STAGE_TYPE_LIGHT
                            3 -> SleepSessionRecord.STAGE_TYPE_REM
                            4 -> SleepSessionRecord.STAGE_TYPE_AWAKE
                            else -> null
                        }
                        val a = inst(start + runStart * 300.0)
                        val b = inst(minOf(end, start + i * 300.0))
                        if (type != null && b.isAfter(a)) stages += SleepSessionRecord.Stage(startTime = a, endTime = b, stage = type)
                        runStart = i
                    }
                }
                out += SleepSessionRecord(
                    startTime = st,
                    startZoneOffset = offset(st),
                    endTime = en,
                    endZoneOffset = offset(en),
                    metadata = meta(key, version),
                    title = "Sleep",
                    stages = stages,
                )
            }
            if (allowed(HeartRateRecord::class)) {
                val samples = s.hr.filter { it.first in start..end && it.second in 25.0..250.0 }
                    .map { HeartRateRecord.Sample(time = inst(it.first), beatsPerMinute = it.second.toLong()) }
                if (samples.isNotEmpty()) {
                    out += HeartRateRecord(
                        startTime = st, startZoneOffset = offset(st), endTime = en, endZoneOffset = offset(en),
                        samples = samples, metadata = meta("$key:hr", version),
                    )
                }
            }
            if (allowed(RestingHeartRateRecord::class)) s.lowestHr?.let {
                out += RestingHeartRateRecord(time = en, zoneOffset = offset(en), beatsPerMinute = it.toLong(), metadata = meta("$key:rhr", version))
            }
            if (allowed(HeartRateVariabilityRmssdRecord::class)) s.hrv?.let {
                out += HeartRateVariabilityRmssdRecord(time = en, zoneOffset = offset(en), heartRateVariabilityMillis = it.coerceIn(1.0, 200.0), metadata = meta("$key:hrv", version))
            }
            if (allowed(OxygenSaturationRecord::class)) s.spo2?.let {
                out += OxygenSaturationRecord(time = en, zoneOffset = offset(en), percentage = Percentage(it.coerceIn(50.0, 100.0)), metadata = meta("$key:spo2", version))
            }
            if (allowed(RespiratoryRateRecord::class)) s.breath?.let {
                out += RespiratoryRateRecord(time = en, zoneOffset = offset(en), rate = it.coerceIn(1.0, 60.0), metadata = meta("$key:breath", version))
            }
        }

        val dayStart = LocalDate.parse(day.ymd).atStartOfDay(zone).toInstant()
        val nowI = Instant.now()
        val dayEnd = minOf(dayStart.plusSeconds(86_400), nowI)
        if (dayEnd.isAfter(dayStart)) {
            day.activity?.let { a ->
                if (allowed(StepsRecord::class)) a.steps?.takeIf { it > 0 }?.let {
                    out += StepsRecord(startTime = dayStart, startZoneOffset = offset(dayStart), endTime = dayEnd, endZoneOffset = offset(dayEnd), count = it.toLong(), metadata = meta("steps:${day.ymd}", version))
                }
                if (allowed(ActiveCaloriesBurnedRecord::class)) a.activeKcal?.takeIf { it > 0 }?.let {
                    out += ActiveCaloriesBurnedRecord(startTime = dayStart, startZoneOffset = offset(dayStart), endTime = dayEnd, endZoneOffset = offset(dayEnd), energy = Energy.kilocalories(it), metadata = meta("kcal:${day.ymd}", version))
                }
                if (allowed(DistanceRecord::class)) a.distanceM?.takeIf { it > 0 }?.let {
                    out += DistanceRecord(startTime = dayStart, startZoneOffset = offset(dayStart), endTime = dayEnd, endZoneOffset = offset(dayEnd), distance = Length.meters(it), metadata = meta("distance:${day.ymd}", version))
                }
            }
            if (allowed(HeartRateRecord::class)) {
                val samples = day.heartHours.mapNotNull { h ->
                    val hour = h.int("hour") ?: return@mapNotNull null
                    val bpm = h.num("median") ?: return@mapNotNull null
                    val t = dayStart.plusSeconds(hour * 3600L + 1800)
                    if (t.isAfter(dayEnd) || bpm !in 25.0..250.0) null else HeartRateRecord.Sample(time = t, beatsPerMinute = bpm.toLong())
                }
                if (samples.isNotEmpty()) {
                    out += HeartRateRecord(
                        startTime = dayStart, startZoneOffset = offset(dayStart), endTime = dayEnd, endZoneOffset = offset(dayEnd),
                        samples = samples, metadata = meta("hourly-hr:${day.ymd}", version),
                    )
                }
            }
        }

        for (w in day.workouts) {
            val st = inst(w.startUnix)
            val en = inst(w.endUnix)
            if (!en.isAfter(st)) continue
            if (allowed(ExerciseSessionRecord::class)) {
                out += ExerciseSessionRecord(
                    startTime = st, startZoneOffset = offset(st), endTime = en, endZoneOffset = offset(en),
                    metadata = meta("workout:${w.id}", version),
                    exerciseType = exerciseType(w.kind),
                    title = w.kind.replaceFirstChar { it.uppercase() },
                )
            }
            if (allowed(HeartRateRecord::class)) {
                val samples = w.hr.filter { it.first >= w.startUnix && it.first <= w.endUnix && it.second in 25.0..250.0 }
                    .map { HeartRateRecord.Sample(time = inst(it.first), beatsPerMinute = it.second.toLong()) }
                if (samples.isNotEmpty()) {
                    out += HeartRateRecord(
                        startTime = st, startZoneOffset = offset(st), endTime = en, endZoneOffset = offset(en),
                        samples = samples, metadata = meta("workout:${w.id}:hr", version),
                    )
                }
            }
        }
    }

    fun exerciseType(kind: String): Int = when (kind.lowercase()) {
        "running" -> ExerciseSessionRecord.EXERCISE_TYPE_RUNNING
        "walking" -> ExerciseSessionRecord.EXERCISE_TYPE_WALKING
        "cycling" -> ExerciseSessionRecord.EXERCISE_TYPE_BIKING
        "strength training" -> ExerciseSessionRecord.EXERCISE_TYPE_STRENGTH_TRAINING
        "yoga" -> ExerciseSessionRecord.EXERCISE_TYPE_YOGA
        "hiking" -> ExerciseSessionRecord.EXERCISE_TYPE_HIKING
        "swimming" -> ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL
        "hiit" -> ExerciseSessionRecord.EXERCISE_TYPE_HIGH_INTENSITY_INTERVAL_TRAINING
        "rowing" -> ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE
        "elliptical" -> ExerciseSessionRecord.EXERCISE_TYPE_ELLIPTICAL
        "dancing" -> ExerciseSessionRecord.EXERCISE_TYPE_DANCING
        else -> ExerciseSessionRecord.EXERCISE_TYPE_OTHER_WORKOUT
    }
}
