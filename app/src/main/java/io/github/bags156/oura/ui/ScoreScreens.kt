@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.str
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.arr
import kotlinx.coroutines.launch

// ── Readiness ────────────────────────────────────────────────────────────────

@Composable
fun ReadinessScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val r = day?.readiness
    val scope = rememberCoroutineScope()
    DetailScaffold("Readiness", onBack = { nav.pop() }) {
        item { DayPager(nav, view) }
        item {
            ScoreHeadline(r?.score, if (r?.restMode == true) "Rest mode" else r?.label, Palette.Readiness, "READINESS")
            if (r == null) Note("Readiness needs a night of sleep data for this day.")
            if (r?.provisional == true) {
                Note("Still learning your baselines — readiness becomes personal after about two weeks of nights.")
            }
            Note(readinessInsight(r?.score))
        }
        if (r != null) {
            item {
                SectionTitle("Contributors")
                Card { ContributorList(r.contributors, Palette.Readiness) }
                if (r.calibrated) CalibratedNote { nav.push(Screen.Calibration) }
            }
        }
        day?.sleep?.let { s ->
            item {
                SectionTitle("Key signals")
                StatRow(
                    Triple("RESTING HR", Fmt.int(s.lowestHr, " bpm"), null),
                    Triple("HRV", Fmt.int(s.hrv, " ms"), null),
                )
                Spacer(Modifier.height(8.dp))
                StatRow(
                    Triple("BODY TEMP", Fmt.tempDelta(s.tempDev), "vs. your baseline"),
                    Triple("RECOVERY INDEX", Fmt.one(s.recoveryH, " h"), "HR settled → wake"),
                )
            }
            item {
                SectionTitle("Trends", action = "See all") { nav.push(Screen.Trends("readiness")) }
                Card { TrendChart(view?.trend("readiness")?.takeLast(30).orEmpty(), Palette.Readiness, height = 120.dp) }
            }
        }
        item {
            SectionTitle("Rest mode")
            Card {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Rest mode", style = MaterialTheme.typography.titleSmall)
                        Note("Feeling unwell or need a break? Activity goals pause and your scores focus on recovery.")
                    }
                    Switch(checked = view?.restActive == true, onCheckedChange = { on -> scope.launch { Actions.setRestMode(on) } })
                }
            }
            Note("Readiness is reconstructed on your phone from Oura's eight contributors and their recovered weights; it tracks Oura's score closely but isn't identical.")
        }
    }
}

private fun readinessInsight(score: Int?): String = when {
    score == null -> ""
    score >= 85 -> "You're well recovered. A good day to push a little harder."
    score >= 70 -> "You're recovered enough to keep your normal routine."
    else -> "Your body is showing signs of strain. Consider taking it easier today."
}

// ── Sleep ────────────────────────────────────────────────────────────────────

@Composable
fun SleepScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val s = day?.sleep
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { DayHeader(nav, view) }
        if (s == null) {
            item {
                Card {
                    Text("No sleep recorded for this day", style = MaterialTheme.typography.titleMedium)
                    Note("Wear the ring to bed and sync in the morning. The ring analyses your night shortly after you wake.")
                }
            }
            return@LazyColumn
        }
        item {
            ScoreHeadline(s.score.score, s.score.label, Palette.Sleep, "SLEEP")
            Text("${Fmt.clock(s.startUnix)} – ${Fmt.clock(s.endUnix)}", style = MaterialTheme.typography.titleMedium)
            Note("Total sleep ${Fmt.dur(s.totalMin)} · time in bed ${Fmt.dur(s.inBedMin)}")
        }
        item {
            SectionTitle("Sleep stages")
            Card {
                if (s.stages5.isNotEmpty() && s.staged) {
                    Hypnogram(s.stages5)
                    Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(Fmt.clock(s.startUnix), style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
                        Text(Fmt.clock(s.endUnix), style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
                    }
                    Spacer(Modifier.height(12.dp))
                    StageBar(s.deepMin ?: 0.0, s.lightMin ?: 0.0, s.remMin ?: 0.0, s.awakeMin ?: 0.0)
                    Spacer(Modifier.height(10.dp))
                    StageRow("Awake", s.awakeMin, s.inBedMin, Palette.Awake)
                    StageRow("REM", s.remMin, s.inBedMin, Palette.Rem)
                    StageRow("Light", s.lightMin, s.inBedMin, Palette.Light)
                    StageRow("Deep", s.deepMin, s.inBedMin, Palette.Deep)
                    Note(
                        when (s.stagingSource) {
                            "ring" -> "Stages from the ring's own sleep analysis."
                            "personal" -> "Stages from your personal model, trained on Oura's staging of your nights."
                            "oura" -> if (Repository.prefs.cloud) "Oura's own sleep stages." else "Oura's own stages, from your imported history."
                            else -> "Stages estimated from heart rate, HRV and movement."
                        },
                    )
                } else {
                    Note("The ring hasn't analysed this night's stages yet — sync again later this morning.")
                }
            }
        }
        item {
            SectionTitle("Contributors")
            Card { ContributorList(s.score.contributors, Palette.Sleep) }
            if (s.score.calibrated) CalibratedNote { nav.push(Screen.Calibration) }
        }
        item {
            SectionTitle("Details")
            Card {
                KeyValue("Efficiency", Fmt.int(s.efficiency, "%"))
                KeyValue("Latency", Fmt.dur(s.latencyMin))
                KeyValue("Awake after falling asleep", Fmt.dur(s.wasoMin))
                KeyValue("Awakenings", Fmt.int(s.awakenings))
                s.metrics?.let { m ->
                    KeyValue("Sleep cycles", Fmt.int(m.num("cycles")))
                    KeyValue("REM latency", Fmt.dur(m.num("rem_latency_min")))
                }
                KeyValue("Lowest heart rate", Fmt.int(s.lowestHr, " bpm"))
                KeyValue("Average heart rate", Fmt.int(s.avgHr, " bpm"))
                KeyValue("Average HRV", Fmt.int(s.hrv, " ms"))
                KeyValue("Breathing rate", Fmt.one(s.breath, " /min"))
                KeyValue("Blood oxygen (SpO₂)", Fmt.int(s.spo2, "%"))
                KeyValue("Skin temperature", Fmt.temp(s.skinTemp))
                KeyValue("Temperature deviation", Fmt.tempDelta(s.tempDev))
            }
        }
        if (s.hr.size > 2) {
            item {
                SectionTitle("Heart rate")
                Card {
                    LineChart(s.hr, Palette.Heart, baseline = s.lowestHr)
                    Note("Lowest ${Fmt.int(s.lowestHr, " bpm")} · ${Fmt.one(s.recoveryH, " h")} before waking")
                }
            }
        }
        if (s.hrvSeries.size > 2) {
            item {
                SectionTitle("Heart rate variability")
                Card {
                    LineChart(s.hrvSeries, Palette.Readiness)
                    Note("Average ${Fmt.int(s.hrv, " ms")} (RMSSD)")
                }
            }
        }
        if (s.spo2Series.size > 2) {
            item {
                SectionTitle("Blood oxygen")
                Card {
                    LineChart(s.spo2Series, Palette.Rem, minY = 85.0, maxY = 100.0)
                    Note("Average ${Fmt.int(s.spo2, "%")}")
                }
            }
        }
        s.autonomic?.let { a ->
            if (a.num("hrv_deep") != null) {
                item {
                    SectionTitle("Recovery by stage")
                    StatRow(
                        Triple("DEEP", Fmt.int(a.num("hrv_deep"), " ms"), Fmt.int(a.num("hr_deep"), " bpm")),
                        Triple("LIGHT", Fmt.int(a.num("hrv_light"), " ms"), Fmt.int(a.num("hr_light"), " bpm")),
                        Triple("REM", Fmt.int(a.num("hrv_rem"), " ms"), Fmt.int(a.num("hr_rem"), " bpm")),
                    )
                }
            }
        }
        if (s.naps.isNotEmpty()) {
            item {
                SectionTitle("Naps")
                Card {
                    for (n in s.naps) KeyValue("${Fmt.clock(n.num("start_unix"))} – ${Fmt.clock(n.num("end_unix"))}", Fmt.dur(n.num("total_min")))
                }
            }
        }
        item {
            val debt = view?.sleepDebt
            if (debt != null && debt.bool("valid")) {
                SectionTitle("Sleep debt")
                Card {
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text(Fmt.dur(debt.num("debt_min")), style = MaterialTheme.typography.headlineSmall, color = Palette.Sleep)
                        Text("  over the last two weeks", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
                    }
                    Note(
                        if (debt.str("need_source") == "age") "Measured against ${Fmt.one(debt.num("need_h"), " h")} a night, the usual need for your age."
                        else "Your sleep need: ${Fmt.one(debt.num("need_h"), " h")} a night, learned from your own sleep.",
                    )
                    val days = debt.arr("days").objects().takeLast(14)
                    if (days.size > 1) {
                        LineChart(days.mapIndexed { i, d -> i.toDouble() to (d.num("total_sleep_min") ?: 0.0) / 60.0 }, Palette.Sleep, height = 80.dp, baseline = debt.num("need_h"))
                    }
                }
            }
        }
        item {
            val b = view?.bedtime
            if (b != null && b.bool("available")) {
                SectionTitle("Bedtime guidance")
                Card {
                    Text("${Fmt.hourOfDay(b.num("window_start_h"))} – ${Fmt.hourOfDay(b.num("window_end_h"))}", style = MaterialTheme.typography.titleLarge, color = Palette.Sleep)
                    Note("Your best nights over the last month started in this window.")
                }
            }
        }
        item {
            SectionTitle("Trends", action = "See all") { nav.push(Screen.Trends("sleep")) }
            Card { TrendChart(view?.trend("sleep")?.takeLast(30).orEmpty(), Palette.Sleep, height = 120.dp) }
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun StageRow(label: String, minutes: Double?, inBed: Double?, color: androidx.compose.ui.graphics.Color) {
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Dot(color, 10)
        Spacer(Modifier.width(8.dp))
        Text(label, modifier = Modifier.weight(1f))
        Text(Fmt.dur(minutes), color = Palette.Text)
        val pct = if (minutes != null && inBed != null && inBed > 0) (minutes / inBed * 100).toInt() else null
        Text(pct?.let { "  $it%" } ?: "", color = Palette.TextFaint, modifier = Modifier.width(48.dp))
    }
}

// ── Activity ─────────────────────────────────────────────────────────────────

@Composable
fun ActivityScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val a = day?.activity
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { DayHeader(nav, view) }
        if (a == null) {
            item {
                Card {
                    Text("No activity recorded for this day", style = MaterialTheme.typography.titleMedium)
                    Note("The ring records movement all day; sync to see it.")
                }
            }
            return@LazyColumn
        }
        item {
            ScoreHeadline(a.score.score, if (a.score.restMode) "Rest mode" else a.score.label, Palette.Activity, "ACTIVITY")
            if (a.partial) Note("Today so far — the score settles at the end of the day.")
        }
        item {
            SectionTitle("Goal progress")
            Card {
                val pct = ((a.activeKcal ?: 0.0) / (a.goalKcal ?: 450.0)).toFloat().coerceIn(0f, 1f)
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(Fmt.int(a.activeKcal), style = MaterialTheme.typography.headlineMedium, color = Palette.Activity)
                    Text(" / ${Fmt.int(a.goalKcal)} active calories", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
                }
                LinearProgressIndicator(progress = { pct }, modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp), color = Palette.Activity, trackColor = Palette.Line)
                Note("Today's target adapts to your readiness.")
            }
        }
        item {
            Spacer(Modifier.height(10.dp))
            StatRow(
                Triple("STEPS", Fmt.steps(a.steps), a.stepGoal?.let { "goal ${Fmt.steps(it)}" }),
                Triple("DISTANCE", Fmt.distance(a.distanceM), null),
                Triple("TOTAL BURN", Fmt.int(a.totalKcal, " cal"), null),
            )
        }
        item {
            SectionTitle("Through the day")
            Card {
                MetBars(a.met15)
                Spacer(Modifier.height(10.dp))
                KeyValue("High activity", Fmt.dur(a.highMin))
                KeyValue("Medium activity", Fmt.dur(a.mediumMin))
                KeyValue("Low activity", Fmt.dur(a.lowMin))
                KeyValue("Inactive time", Fmt.dur(a.inactiveMin))
                KeyValue("Long inactive periods (1 h+)", Fmt.int(a.longInactive?.toDouble()))
            }
        }
        item {
            SectionTitle("Contributors")
            Card { ContributorList(a.score.contributors, Palette.Activity) }
            if (a.score.calibrated) CalibratedNote { nav.push(Screen.Calibration) }
        }
        item {
            SectionTitle("Workouts")
            val workouts = day?.workouts.orEmpty()
            if (workouts.isEmpty()) Note("No workouts logged this day.")
            for (w in workouts) {
                Card(Modifier.padding(bottom = 8.dp), onClick = { nav.push(Screen.WorkoutDetail(w.id)) }) {
                    Row {
                        Text(w.kind.replaceFirstChar { it.uppercase() }, modifier = Modifier.weight(1f))
                        Text("${Fmt.dur(w.durationMin)} · ${Fmt.int(w.kcal)} cal", color = Palette.TextDim)
                    }
                }
            }
            OutlinedButton(onClick = { nav.push(Screen.Workout) }, modifier = Modifier.padding(top = 6.dp)) { Text("Start or log a workout") }
        }
        item {
            SectionTitle("Trends", action = "See all") { nav.push(Screen.Trends("activity")) }
            Card { TrendChart(view?.trend("activity")?.takeLast(30).orEmpty(), Palette.Activity, height = 120.dp) }
            Note("Steps and distance are estimated from the ring's movement intensity.")
            Spacer(Modifier.height(24.dp))
        }
    }
}
