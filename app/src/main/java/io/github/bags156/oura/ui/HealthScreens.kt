@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.str
import kotlin.math.roundToInt

data class Metric(val key: String, val label: String, val color: Color, val unit: String)

val METRICS = listOf(
    Metric("readiness", "Readiness", Palette.Readiness, "score"),
    Metric("sleep", "Sleep score", Palette.Sleep, "score"),
    Metric("activity", "Activity score", Palette.Activity, "score"),
    Metric("rhr", "Resting heart rate", Palette.Heart, "bpm"),
    Metric("hrv", "HRV", Palette.Readiness, "ms"),
    Metric("temp_dev", "Temperature deviation", Palette.Warn, "c_delta"),
    Metric("total_sleep_min", "Total sleep", Palette.Sleep, "min"),
    Metric("deep_min", "Deep sleep", Palette.Deep, "min"),
    Metric("rem_min", "REM sleep", Palette.Rem, "min"),
    Metric("efficiency", "Sleep efficiency", Palette.Sleep, "pct"),
    Metric("bedtime_h", "Bedtime", Palette.Sleep, "hour"),
    Metric("spo2", "Blood oxygen", Palette.Rem, "pct"),
    Metric("breath", "Breathing rate", Palette.Readiness, "breath"),
    Metric("steps", "Steps", Palette.Activity, "count"),
    Metric("active_kcal", "Active calories", Palette.Activity, "kcal"),
    Metric("inactive_min", "Inactive time", Palette.TextDim, "min"),
    Metric("stressed_min", "Stressed time", Palette.Stressed, "min"),
    Metric("restored_min", "Restored time", Palette.Restored, "min"),
)

private fun fmtMetric(v: Double?, unit: String): String = when (unit) {
    "breath" -> Fmt.one(v, " /min")
    "count" -> Fmt.steps(v)
    else -> Fmt.contributor(v, unit)
}

@Composable
fun HealthScreen(nav: Nav, view: AppView?) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { Text("Health", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(vertical = 12.dp)) }
        if (view == null || !view.hasData) {
            item { Note("Your long-term health picture fills in as nights accumulate.") }
            return@LazyColumn
        }
        item { HealthRadarCard(nav, view) }
        item { LabsAndGlucoseCards(nav, view) }
        // resilience
        item {
            val r = view.resilience
            SectionTitle("Resilience", action = "Details") { nav.push(Screen.Resilience) }
            Card(onClick = { nav.push(Screen.Resilience) }) {
                if (r.bool("available")) {
                    Text(r.str("level") ?: "—", style = MaterialTheme.typography.headlineSmall, color = Palette.Restored)
                    Note("How well you've been balancing stress and recovery over two weeks.")
                } else {
                    Text("Building…", style = MaterialTheme.typography.titleMedium)
                    Note("Needs about a week of nights and daytime heart rate.")
                }
            }
        }
        // cardio capacity
        item {
            SectionTitle("Cardio capacity")
            Card {
                val vo2 = view.fitness.num("vo2max")
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(Fmt.one(vo2), style = MaterialTheme.typography.headlineMedium, color = Palette.Heart)
                    Text("  VO₂ max (ml/kg/min)", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
                }
                Note(vo2MethodText(view.fitness))
            }
        }
        item { CardioAgeCard(nav, view) }
        // symptom radar
        item {
            val sy = view.symptoms
            SectionTitle("Symptom radar", action = "Details") { nav.push(Screen.Symptoms) }
            Card(onClick = { nav.push(Screen.Symptoms) }) {
                if (sy.bool("available")) {
                    val status = sy.str("status") ?: ""
                    Text(symptomLabel(status), style = MaterialTheme.typography.titleMedium, color = symptomColor(status))
                    Note("Watches your temperature, resting heart rate and HRV for early signs of strain or illness.")
                } else {
                    Text("Learning your baselines", style = MaterialTheme.typography.titleMedium)
                    Note("Needs about two weeks of nights.")
                }
            }
        }
        // trends quick grid
        item {
            SectionTitle("Trends")
            for (m in METRICS.take(9)) {
                val values = view.trend(m.key).takeLast(30)
                if (values.size < 2) continue
                Card(Modifier.padding(bottom = 8.dp), onClick = { nav.push(Screen.Trends(m.key)) }) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(m.label, modifier = Modifier.weight(1f))
                        Text(fmtMetric(values.last().second, m.unit), color = m.color)
                    }
                    LineChart(values.mapIndexed { i, p -> i.toDouble() to p.second }, m.color, height = 48.dp)
                }
            }
            Pill("All trends", Palette.Readiness) { nav.push(Screen.Trends("readiness")) }
            Spacer(Modifier.height(24.dp))
        }
    }
}

fun symptomLabel(status: String): String = when (status) {
    "NO_SIGNS" -> "No signs"
    "MINOR_SIGNS" -> "Minor signs"
    "MAJOR_SIGNS" -> "Major signs"
    else -> status.lowercase().replace('_', ' ').replaceFirstChar { it.uppercase() }.ifBlank { "—" }
}

fun symptomColor(status: String): Color = when (status) {
    "NO_SIGNS" -> Palette.Good
    "MINOR_SIGNS" -> Palette.Warn
    "MAJOR_SIGNS" -> Palette.Bad
    else -> Palette.TextDim
}

@Composable
fun TrendsScreen(nav: Nav, view: AppView?, initial: String) {
    var metric by remember { mutableStateOf(METRICS.firstOrNull { it.key == initial } ?: METRICS.first()) }
    var range by remember { mutableIntStateOf(30) }
    DetailScaffold("Trends", onBack = { nav.pop() }) {
        item {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (m in METRICS) {
                    FilterChip(selected = m == metric, onClick = { metric = m }, label = { Text(m.label) })
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.padding(top = 4.dp)) {
                val ranges = if ((view?.history.int("imported_days") ?: 0) > 0) listOf(7, 30, 90, 365) else listOf(7, 30, 90)
                for (r in ranges) FilterChip(selected = range == r, onClick = { range = r }, label = { Text(if (r == 365) "1 year" else "$r days") })
            }
        }
        item {
            val values = view?.trend(metric.key)?.takeLast(range).orEmpty()
            Card(Modifier.padding(top = 10.dp)) {
                Text(metric.label, style = MaterialTheme.typography.titleMedium)
                if (values.isNotEmpty()) {
                    val avg = values.map { it.second }.average()
                    Note("Average ${fmtMetric(avg, metric.unit)} · latest ${fmtMetric(values.last().second, metric.unit)}")
                }
                TrendChart(values, metric.color, height = 200.dp, format = { fmtMetric(it, metric.unit) })
                view?.history?.str("through_ymd")?.let { through ->
                    Note("Includes your imported Oura history through ${Fmt.dayTitle(through)}.")
                }
            }
        }
        item {
            val values = view?.trend(metric.key)?.takeLast(range).orEmpty()
            if (values.size >= 4) {
                val half = values.size / 2
                val a = values.take(half).map { it.second }.average()
                val b = values.drop(half).map { it.second }.average()
                val change = if (a != 0.0) ((b - a) / kotlin.math.abs(a) * 100).roundToInt() else 0
                Note("Second half of the period vs. first half: ${if (change >= 0) "+" else ""}$change%")
            }
            for ((ymd, v) in values.reversed().take(14)) KeyValue(Fmt.dayTitle(ymd), fmtMetric(v, metric.unit))
        }
    }
}

@Composable
fun ResilienceScreen(nav: Nav, view: AppView?) {
    val r = view?.resilience
    DetailScaffold("Resilience", onBack = { nav.pop() }) {
        item {
            Text(if (r.bool("available")) (r.str("level") ?: "—") else "Building…", style = MaterialTheme.typography.headlineMedium, color = Palette.Restored, modifier = Modifier.padding(vertical = 12.dp))
            Note("Resilience reflects how well you've balanced daytime stress with recovery during the day and at night over the past 14 days. Levels: Limited, Adequate, Solid, Strong, Exceptional.")
        }
        if (r.bool("available")) {
            item {
                SectionTitle("Contributors")
                Card {
                    KeyValue("Sleep recovery", Fmt.int(r.num("sleep_recovery")))
                    ScoreBar(r.num("sleep_recovery")?.toInt(), Palette.Restored)
                    KeyValue("Daytime recovery", Fmt.int(r.num("daytime_recovery")))
                    ScoreBar(r.num("daytime_recovery")?.toInt(), Palette.Restored)
                    KeyValue("Stress load (higher is lighter)", Fmt.int(r.num("stress_load")))
                    ScoreBar(r.num("stress_load")?.toInt(), Palette.Stressed)
                }
            }
        }
        item {
            Note(
                if (r.str("source") == "oura") "Oura's own resilience level and contributors, from your account."
                else "This is the app's own estimate built from your ring's heart rate, HRV and movement — Oura's resilience model isn't public.",
            )
        }
    }
}

@Composable
fun StressScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val st = day?.stress
    DetailScaffold("Stress", onBack = { nav.pop() }) {
        item { DayPager(nav, view) }
        if (st == null) {
            item {
                Note(
                    if (view?.stressAvailable == true) "No daytime readings for this day."
                    else "Daytime stress needs a few days of daytime heart-rate readings while you're still. Keep the ring on during the day.",
                )
            }
            return@DetailScaffold
        }
        item {
            Text(st.summary, style = MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(vertical = 8.dp))
            if (st.timeline.any { it != null }) {
                Card {
                    StressStrip(st.timeline)
                    Spacer(Modifier.height(10.dp))
                    StressLegend()
                    if (st.j.optString("timeline_source") == "heart_rate") {
                        Spacer(Modifier.height(6.dp))
                        Note("Oura shares only the day's totals, so the moments are placed from your heart rate while you were still: the highest readings count as stressed and the lowest as restored, as many as Oura reported.")
                    }
                }
            } else {
                Note("Oura's daily summary: time spent stressed and restored. Oura doesn't share the minute-by-minute timeline.")
            }
        }
        item {
            SectionTitle("Time in each state")
            Card {
                KeyValue("Stressed", Fmt.dur(st.stressed), valueColor = Palette.Stressed)
                KeyValue("Engaged", Fmt.dur(st.engaged), valueColor = Palette.Engaged)
                KeyValue("Relaxed", Fmt.dur(st.relaxed), valueColor = Palette.Relaxed)
                KeyValue("Restored", Fmt.dur(st.restored), valueColor = Palette.Restored)
            }
            Note("Each 15-minute stretch where you were still is compared with your own daytime heart rate and HRV. Moving time is left out. This is the app's estimate, not Oura's stress model.")
        }
        item {
            SectionTitle("Trends", action = "See all") { nav.push(Screen.Trends("stressed_min")) }
            Card { TrendChart(view?.trend("stressed_min")?.takeLast(30).orEmpty(), Palette.Stressed, height = 110.dp) }
        }
    }
}

@Composable
fun SymptomsScreen(nav: Nav, view: AppView?) {
    val sy = view?.symptoms
    DetailScaffold("Symptom radar", onBack = { nav.pop() }) {
        item {
            val status = sy.str("status") ?: ""
            Text(if (sy.bool("available")) symptomLabel(status) else "Learning", style = MaterialTheme.typography.headlineMedium, color = symptomColor(status), modifier = Modifier.padding(vertical = 10.dp))
            Note("Compares last night's temperature, resting heart rate and HRV with your personal ranges. Several moving the wrong way together can be an early sign your body is fighting something.")
        }
        item {
            SectionTitle("Signals")
            Card {
                for (b in sy.arr("biomarkers").objects()) {
                    val flagged = b.bool("indicatesSymptoms")
                    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        Row {
                            Text(b.optString("label").replaceFirstChar { it.uppercase() }, modifier = Modifier.weight(1f))
                            Text(
                                when (b.optString("type")) {
                                    "TemperatureDeviation" -> Fmt.tempDelta(b.num("value"))
                                    "LowestHeartRate" -> Fmt.int(b.num("value"), " bpm")
                                    else -> Fmt.int(b.num("value"), " ms")
                                },
                                color = if (flagged) Palette.Warn else Palette.Text,
                            )
                        }
                        val lo = b.num("lower")
                        val hi = b.num("upper")
                        if (lo != null && hi != null) {
                            Note(
                                "Your usual range: " + when (b.optString("type")) {
                                    "TemperatureDeviation" -> "${Fmt.tempDelta(lo)} to ${Fmt.tempDelta(hi)}"
                                    "LowestHeartRate" -> "${lo.roundToInt()}–${hi.roundToInt()} bpm"
                                    else -> "${lo.roundToInt()}–${hi.roundToInt()} ms"
                                },
                            )
                        }
                    }
                }
            }
            Note("Not a medical device and not a diagnosis.")
        }
    }
}
