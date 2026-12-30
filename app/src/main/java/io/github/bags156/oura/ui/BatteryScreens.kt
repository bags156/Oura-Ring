package io.github.bags156.oura.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.num
import org.json.JSONObject

/** Body battery colour: green when charged, amber in the middle, red when low. */
fun energyColor(level: Double?): Color = when {
    level == null -> Palette.TextDim
    level >= 60 -> Palette.Good
    level >= 30 -> Palette.Warn
    else -> Palette.Bad
}

private fun JSONObject.levels(): List<Double?> {
    val a = optJSONArray("levels") ?: return emptyList()
    return (0 until a.length()).map { if (a.isNull(it)) null else a.optDouble(it) }
}

/** The level a day card shows: right now for today, otherwise where the day ended. */
private fun shownLevel(day: DayView, now: JSONObject?): Double? {
    val b = day.j.optJSONObject("body_battery") ?: return null
    return if (day.isToday && now != null && !now.bool("stale")) now.num("level") else b.num("end")
}

/** The day's level by quarter-hour, midnight to midnight, on a fixed 0–100 scale. */
@Composable
fun BatteryChart(levels: List<Double?>, modifier: Modifier = Modifier, height: Dp = 96.dp, hours: Boolean = false) {
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(height)) {
            val w = size.width
            val h = size.height
            val x = { i: Int -> w * i / 95f }
            val y = { v: Double -> h - (v.coerceIn(0.0, 100.0) / 100.0 * h).toFloat() }
            for (g in listOf(25.0, 50.0, 75.0)) {
                drawLine(Palette.Line, Offset(0f, y(g)), Offset(w, y(g)), strokeWidth = 1f)
            }
            // filled area and line, broken where there's no level (future, or no data)
            var start = -1
            fun flush(end: Int) {
                if (start < 0 || end - start < 1) return
                val line = Path()
                val area = Path()
                for (i in start..end) {
                    val v = levels[i] ?: continue
                    if (i == start) {
                        line.moveTo(x(i), y(v))
                        area.moveTo(x(i), h)
                        area.lineTo(x(i), y(v))
                    } else {
                        line.lineTo(x(i), y(v))
                        area.lineTo(x(i), y(v))
                    }
                }
                area.lineTo(x(end), h)
                area.close()
                val c = energyColor(levels[end])
                drawPath(area, c.copy(alpha = 0.18f))
                drawPath(line, c, style = Stroke(width = 2.5.dp.toPx()))
            }
            for (i in levels.indices) {
                if (levels[i] != null) {
                    if (start < 0) start = i
                } else if (start >= 0) {
                    flush(i - 1)
                    start = -1
                }
            }
            if (start >= 0) flush(levels.lastIndex)
        }
        if (hours) {
            Row(Modifier.fillMaxWidth().padding(top = 4.dp)) {
                for ((i, label) in listOf("12a", "6a", "12p", "6p", "12a").withIndex()) {
                    Text(
                        label,
                        style = MaterialTheme.typography.labelSmall,
                        color = Palette.TextFaint,
                        modifier = Modifier.weight(1f),
                        textAlign = when (i) {
                            0 -> androidx.compose.ui.text.style.TextAlign.Start
                            4 -> androidx.compose.ui.text.style.TextAlign.End
                            else -> androidx.compose.ui.text.style.TextAlign.Center
                        },
                    )
                }
            }
        }
    }
}

/** Today screen card. */
@Composable
fun BodyBatteryCard(nav: Nav, day: DayView, view: AppView) {
    val b = day.j.optJSONObject("body_battery") ?: return
    val level = shownLevel(day, view.j.optJSONObject("body_battery"))
    SectionTitle("Body battery", action = "Details") { nav.push(Screen.BodyBattery) }
    Card(onClick = { nav.push(Screen.BodyBattery) }) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                level?.let { "${it.toInt()}" } ?: "—",
                fontSize = 40.sp,
                fontWeight = FontWeight.Light,
                color = energyColor(level),
            )
            Spacer(Modifier.padding(horizontal = 8.dp))
            Column(Modifier.weight(1f)) {
                Text(if (day.isToday) "Right now" else "At the end of the day", style = MaterialTheme.typography.titleSmall)
                val wake = b.num("wake")
                val night = b.num("night_charge")
                Note(
                    when {
                        wake != null && night != null -> "Woke at ${wake.toInt()} · ${signed(night)} overnight"
                        wake != null -> "Woke at ${wake.toInt()}"
                        else -> "High ${Fmt.int(b.num("high"))} · low ${Fmt.int(b.num("low"))}"
                    },
                )
            }
        }
        BatteryChart(b.levels(), Modifier.padding(top = 8.dp), height = 72.dp)
        if (b.bool("settling")) Note("Still settling: it carries over from day to day, so the first days are a guess.")
    }
}

private fun signed(v: Double): String = if (v >= 0) "+${v.toInt()}" else "${v.toInt()}"

@Composable
fun BodyBatteryScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val b = day?.j?.optJSONObject("body_battery")
    DetailScaffold("Body battery", onBack = { nav.pop() }) {
        if (day == null || b == null) {
            item { Note("No body battery for this day yet: it needs a night of sleep and the day's activity.", Modifier.padding(vertical = 12.dp)) }
            return@DetailScaffold
        }
        item {
            val level = shownLevel(day, view?.j?.optJSONObject("body_battery"))
            Text(Fmt.dayTitle(day.ymd), style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 8.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(level?.let { "${it.toInt()}" } ?: "—", fontSize = 56.sp, fontWeight = FontWeight.Light, color = energyColor(level))
                Text(
                    if (day.isToday) "  right now" else "  at midnight",
                    style = MaterialTheme.typography.bodyMedium,
                    color = Palette.TextDim,
                    modifier = Modifier.padding(bottom = 12.dp),
                )
            }
            Card { BatteryChart(b.levels(), height = 140.dp, hours = true) }
        }
        item {
            SectionTitle("Overnight")
            Card {
                KeyValue("Before sleep", Fmt.int(b.num("before_sleep")))
                KeyValue("On waking", Fmt.int(b.num("wake")))
                b.num("night_charge")?.let { KeyValue("Charged", signed(it)) }
                Note("Sleep charges it faster when your heart rate is low and your HRV high for you, and in deep sleep; time awake in bed barely charges.")
            }
        }
        item {
            SectionTitle("Through the day")
            Card {
                KeyValue("Highest", Fmt.int(b.num("high")))
                KeyValue("Lowest", Fmt.int(b.num("low")))
                KeyValue("Activity", "−${Fmt.int(b.num("drained_activity"))}")
                if (b.bool("has_stress")) {
                    KeyValue("Stress", "−${Fmt.int(b.num("drained_stress"))}")
                    KeyValue("Calm and awake", "−${Fmt.int(b.num("drained_awake"))}")
                    KeyValue("Restored moments", "+${Fmt.int(b.num("charged_rest"))}")
                } else {
                    KeyValue("Being awake", "−${Fmt.int(b.num("drained_awake"))}")
                }
            }
        }
        item {
            SectionTitle("How it works")
            Card {
                Note(
                    "A 0–100 gauge of your energy, like Garmin's Body Battery. Sleep refills it, and so do restored moments " +
                        "in the day. Activity drains it (about 7 an hour at a brisk walk, 20 at a run), stress drains it (10 an hour " +
                        "when stressed, 3 when engaged), and being awake drains it a little. It carries over from one day to the next.",
                )
                Spacer(Modifier.height(6.dp))
                Note(
                    "Garmin's formula isn't public, so this is the app's own version. Oura has no body battery, so there's " +
                        "nothing to check it against: read it as a guide to how your day is going, not a measurement.",
                )
                if (Repository.prefs.cloud) {
                    Spacer(Modifier.height(6.dp))
                    Note(
                        "Oura's API only gives each day's stressed and restored minutes, so the moments are placed using your " +
                            "heart rate while you're still: the highest readings count as stressed, as many as Oura reported.",
                    )
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}
