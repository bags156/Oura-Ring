package io.github.bags156.oura.data

import org.json.JSONArray
import org.json.JSONObject

// Thin, null-safe readers over the Rust view-model JSON (rust/ring-core/src/view.rs).

fun JSONObject?.num(key: String): Double? {
    if (this == null || !has(key) || isNull(key)) return null
    val v = optDouble(key, Double.NaN)
    return if (v.isNaN() || v.isInfinite()) null else v
}

fun JSONObject?.int(key: String): Int? = num(key)?.toInt()
fun JSONObject?.str(key: String): String? =
    if (this == null || !has(key) || isNull(key)) null else optString(key)
fun JSONObject?.bool(key: String): Boolean = this?.optBoolean(key, false) ?: false
fun JSONObject?.obj(key: String): JSONObject? =
    if (this == null || !has(key) || isNull(key)) null else optJSONObject(key)
fun JSONObject?.arr(key: String): JSONArray? =
    if (this == null || !has(key) || isNull(key)) null else optJSONArray(key)

fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it) }

fun JSONArray?.doubles(): List<Double?> =
    if (this == null) emptyList() else (0 until length()).map { i ->
        if (isNull(i)) null else optDouble(i, Double.NaN).takeUnless { it.isNaN() }
    }

/** `[[x, y], …]` → pairs, skipping malformed entries. */
fun JSONArray?.points(): List<Pair<Double, Double>> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { i ->
        val p = optJSONArray(i) ?: return@mapNotNull null
        val x = p.optDouble(0, Double.NaN)
        val y = p.optDouble(1, Double.NaN)
        if (x.isNaN() || y.isNaN()) null else x to y
    }

class Contributor(val j: JSONObject) {
    val key: String get() = j.optString("key")
    val label: String get() = j.optString("label")
    val score: Int? get() = j.int("score")
    val value: Double? get() = j.num("value")
    val unit: String get() = j.optString("unit")
    val weight: Double get() = j.optDouble("weight", 0.0)
    val note: String get() = j.optString("note")
    val calibrated: Boolean get() = j.bool("calibrated")
}

class Score(val j: JSONObject) {
    val score: Int? get() = j.int("score")
    val label: String? get() = j.str("label")
    val provisional: Boolean get() = j.bool("provisional")
    val restMode: Boolean get() = j.bool("rest_mode")
    /** Scored on curves fitted to your imported Oura history. */
    val calibrated: Boolean get() = j.bool("calibrated")
    val contributors: List<Contributor> get() = j.arr("contributors").objects().map(::Contributor)
}

class SleepView(val j: JSONObject) {
    val score: Score get() = Score(j)
    val startUnix: Double? get() = j.num("start_unix")
    val endUnix: Double? get() = j.num("end_unix")
    val inBedMin: Double? get() = j.num("in_bed_min")
    val totalMin: Double? get() = j.num("total_min")
    val totalWithNapsMin: Double? get() = j.num("total_with_naps_min")
    val efficiency: Double? get() = j.num("efficiency")
    val latencyMin: Double? get() = j.num("latency_min")
    val wasoMin: Double? get() = j.num("waso_min")
    val awakenings: Double? get() = j.num("awakenings")
    val deepMin: Double? get() = j.num("deep_min")
    val lightMin: Double? get() = j.num("light_min")
    val remMin: Double? get() = j.num("rem_min")
    val awakeMin: Double? get() = j.num("awake_min")
    val lowestHr: Double? get() = j.num("lowest_hr")
    val avgHr: Double? get() = j.num("avg_hr")
    val hrv: Double? get() = j.num("hrv")
    val breath: Double? get() = j.num("breath")
    val spo2: Double? get() = j.num("spo2")
    val skinTemp: Double? get() = j.num("skin_temp")
    val tempDev: Double? get() = j.num("temp_dev")
    val recoveryH: Double? get() = j.num("recovery_h")
    val staged: Boolean get() = j.bool("staged")
    val stagingSource: String? get() = j.str("staging_source")
    /** 5-minute stage codes: 1 deep, 2 light, 3 REM, 4 awake, 0 unknown. */
    val stages5: List<Int> get() = j.arr("stages_5min").doubles().map { it?.toInt() ?: 0 }
    val hr: List<Pair<Double, Double>> get() = j.arr("hr").points()
    val hrvSeries: List<Pair<Double, Double>> get() = j.arr("hrv_series").points()
    val spo2Series: List<Pair<Double, Double>> get() = j.arr("spo2_series").points()
    val motion: List<Pair<Double, Double>> get() = j.arr("motion").points()
    val autonomic: JSONObject? get() = j.obj("autonomic")
    val metrics: JSONObject? get() = j.obj("metrics")
    val naps: List<JSONObject> get() = j.arr("naps").objects()
}

class ActivityView(val j: JSONObject) {
    val score: Score get() = Score(j)
    val steps: Double? get() = j.num("steps")
    val stepGoal: Double? get() = j.num("step_goal")
    val activeKcal: Double? get() = j.num("active_kcal")
    val totalKcal: Double? get() = j.num("total_kcal")
    val distanceM: Double? get() = j.num("distance_m")
    val goalKcal: Double? get() = j.num("goal_kcal")
    val goalPct: Double? get() = j.num("goal_pct")
    val inactiveMin: Double? get() = j.num("inactive_min")
    val lowMin: Double? get() = j.num("low_min")
    val mediumMin: Double? get() = j.num("medium_min")
    val highMin: Double? get() = j.num("high_min")
    val longInactive: Int? get() = j.int("long_inactive")
    val met15: List<Double?> get() = j.arr("met_15min").doubles()
    val partial: Boolean get() = j.bool("partial")
}

class StressView(val j: JSONObject) {
    val stressed: Double get() = j.num("stressed_min") ?: 0.0
    val engaged: Double get() = j.num("engaged_min") ?: 0.0
    val relaxed: Double get() = j.num("relaxed_min") ?: 0.0
    val restored: Double get() = j.num("restored_min") ?: 0.0
    val summary: String get() = j.optString("summary", "Normal")
    val timeline: List<String?> get() {
        val a = j.arr("timeline") ?: return emptyList()
        return (0 until a.length()).map { if (a.isNull(it)) null else a.optString(it) }
    }
}

class Workout(val j: JSONObject) {
    val id: Long get() = j.optLong("id")
    val startUnix: Double get() = j.optDouble("start_unix", 0.0)
    val endUnix: Double get() = j.optDouble("end_unix", 0.0)
    val durationMin: Double get() = j.optDouble("duration_min", 0.0)
    val kind: String get() = j.optString("kind")
    val avgHr: Double? get() = j.num("avg_hr")
    val maxHr: Double? get() = j.num("max_hr")
    val kcal: Double? get() = j.num("kcal")
    val hr: List<Pair<Double, Double>> get() = j.arr("hr").points()
    val source: String get() = j.optString("source")
}

class DayView(val j: JSONObject) {
    val ymd: String get() = j.optString("ymd")
    val isToday: Boolean get() = j.bool("is_today")
    val readiness: Score? get() = j.obj("readiness")?.let(::Score)
    val sleep: SleepView? get() = j.obj("sleep")?.let(::SleepView)
    val activity: ActivityView? get() = j.obj("activity")?.let(::ActivityView)
    val stress: StressView? get() = j.obj("stress")?.let(::StressView)
    val heartHours: List<JSONObject> get() = j.arr("heart_hours").objects()
    val workouts: List<Workout> get() = j.arr("workouts").objects().map(::Workout)
    val tags: List<JSONObject> get() = j.arr("tags").objects()
    /** "ring" (this app's data), "oura" (imported Oura history), or "" for recent days */
    val source: String get() = j.optString("source")
    /** No data for this date */
    val empty: Boolean get() = j.bool("empty")
}

class AppView(val j: JSONObject) {
    val hasData: Boolean get() = j.bool("has_data")
    val error: String? get() = j.str("error")
    val days: List<DayView> by lazy { j.arr("days").objects().map(::DayView) }
    val device: JSONObject? get() = j.obj("device")
    val digest: String? get() = j.str("digest")
    val latestHr: JSONObject? get() = j.obj("latest_hr")
    val trends: JSONObject? get() = j.obj("trends")
    val sleepDebt: JSONObject? get() = j.obj("sleep_debt")
    val symptoms: JSONObject? get() = j.obj("symptoms")
    val fitness: JSONObject? get() = j.obj("fitness")
    val resilience: JSONObject? get() = j.obj("resilience")
    val bedtime: JSONObject? get() = j.obj("bedtime")
    val stressAvailable: Boolean get() = j.bool("stress_available")
    val detected: List<JSONObject> get() = j.arr("detected_activities").objects()
    val restActive: Boolean get() = j.obj("rest_mode").bool("active")
    val clockWarnings: List<String> get() {
        val a = j.arr("clock_warnings") ?: return emptyList()
        return (0 until a.length()).mapNotNull { i ->
            a.optJSONObject(i)?.optString("message")?.takeIf { it.isNotBlank() } ?: a.optString(i).takeIf { it.isNotBlank() }
        }
    }
    val goals: JSONObject? get() = j.obj("goals")
    val calibration: JSONObject? get() = j.obj("calibration")
    /** Every date with data: ymd → (readiness, sleep, from Oura history) */
    val calendar: Map<String, Triple<Double?, Double?, Boolean>> by lazy {
        val a = j.arr("calendar")
        if (a == null) emptyMap() else (0 until a.length()).mapNotNull { i ->
            val e = a.optJSONArray(i) ?: return@mapNotNull null
            val num = { k: Int -> if (e.isNull(k)) null else e.optDouble(k).takeIf { !it.isNaN() } }
            e.optString(0) to Triple(num(1), num(2), e.optString(3) == "o")
        }.toMap()
    }
    val history: JSONObject? get() = j.obj("history")

    fun trend(key: String): List<Pair<String, Double>> {
        val a = trends.arr(key) ?: return emptyList()
        return (0 until a.length()).mapNotNull { i ->
            val p = a.optJSONArray(i) ?: return@mapNotNull null
            val v = p.optDouble(1, Double.NaN)
            if (v.isNaN()) null else p.optString(0) to v
        }
    }
}
