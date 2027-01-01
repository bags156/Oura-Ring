package io.github.bags156.oura.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.num
import kotlinx.coroutines.launch
import org.json.JSONObject

// ── level → colour and words ─────────────────────────────────────────────────

/** Green when charged, amber in the middle, red when low. */
fun energyColor(level: Double?): Color = when {
    level == null -> Palette.TextDim
    level >= 60 -> Palette.Good
    level >= 30 -> Palette.Warn
    else -> Palette.Bad
}

private fun energyWord(level: Double?): String = when {
    level == null -> "—"
    level >= 75 -> "Charged"
    level >= 50 -> "Steady"
    level >= 25 -> "Running low"
    else -> "Drained"
}

/** The chart's fill runs green at the top, amber in the middle, red at the bottom. */
private val levelStops = arrayOf(0f to Palette.Good, 0.45f to Palette.Warn, 1f to Palette.Bad)

private fun JSONObject.levels(): List<Double?> {
    val a = optJSONArray("levels") ?: return emptyList()
    return (0 until a.length()).map { if (a.isNull(it)) null else a.optDouble(it) }
}

private fun JSONObject.ranges(key: String): List<IntRange> {
    val a = optJSONArray(key) ?: return emptyList()
    return (0 until a.length()).mapNotNull { i -> a.optJSONArray(i)?.let { it.optInt(0) until it.optInt(1) } }
}

internal fun battery(day: DayView?): JSONObject? = day?.j?.optJSONObject("body_battery")

private fun now(view: AppView?): JSONObject? = view?.j?.optJSONObject("body_battery")

/**
 * The level a day shows: for today, the level at your last reading (none if that was
 * hours ago); otherwise where the day's readings ended.
 */
private fun shownLevel(day: DayView, view: AppView?): Double? {
    val b = battery(day) ?: return null
    val now = now(view)
    return if (day.isToday && now != null) now.num("level") else b.num("end")
}

/** "right now", "as of 3:15 PM", "No readings since 4:45 PM yesterday", "at midnight"… */
private fun levelCaption(day: DayView, view: AppView?): String {
    val b = battery(day)
    val now = now(view)
    if (day.isToday && now != null) {
        val asOf = now.num("as_of_unix")
        val whenText = Fmt.clock(asOf) + when (now.optInt("as_of_day_offset", 0)) {
            0 -> ""
            -1 -> " yesterday"
            else -> " " + asOf?.let {
                java.time.Instant.ofEpochSecond(it.toLong()).atZone(java.time.ZoneId.systemDefault())
                    .dayOfWeek.getDisplayName(java.time.format.TextStyle.FULL, java.util.Locale.getDefault())
            }.orEmpty()
        }
        return when (now.optString("reason")) {
            "no_readings" -> "No readings since $whenText"
            "needs_night" -> "Starts again after a night with the ring on"
            else -> if (asOf != null && System.currentTimeMillis() / 1000.0 - asOf > 30 * 60) "as of $whenText" else "right now"
        }
    }
    val endQ = b?.num("end_q") ?: return "No readings"
    return if (endQ >= 95) "at midnight" else "at " + Fmt.hourOfDay((endQ + 1) / 4.0)
}

/** Whether the day has any level at all. */
private fun hasLevels(b: JSONObject): Boolean = b.num("end") != null

private fun weekday(ymd: String): String = runCatching {
    java.time.LocalDate.parse(ymd).dayOfWeek.getDisplayName(java.time.format.TextStyle.SHORT, java.util.Locale.getDefault())
}.getOrDefault(ymd.takeLast(2))

/** What recharged you: the night that ended this morning, plus restored moments. */
private fun charged(b: JSONObject): Double? =
    (b.num("night_charge") ?: b.num("charged_sleep"))?.let { it + (b.num("charged_rest") ?: 0.0) }

private fun signed(v: Double?): String = when {
    v == null -> "—"
    v >= 0 -> "+${v.toInt()}"
    else -> "−${(-v).toInt()}"
}

// ── pieces ───────────────────────────────────────────────────────────────────

/** A battery that fills to the level, in the level's colour. */
@Composable
fun BatteryGlyph(level: Double?, modifier: Modifier = Modifier, width: Dp = 22.dp, height: Dp = 40.dp) {
    val c = energyColor(level)
    Canvas(modifier.size(width, height)) {
        val nubH = size.height * 0.08f
        val nubW = size.width * 0.42f
        val stroke = 2.dp.toPx()
        val body = Size(size.width - stroke, size.height - nubH - stroke)
        val top = nubH + stroke / 2
        drawRoundRect(c.copy(alpha = 0.9f), Offset((size.width - nubW) / 2, 0f), Size(nubW, nubH + 1f), CornerRadius(2f, 2f))
        drawRoundRect(Palette.TextFaint, Offset(stroke / 2, top), body, CornerRadius(5.dp.toPx()), style = Stroke(stroke))
        val inset = stroke * 1.8f
        val inner = Size(body.width - inset * 2 + stroke, body.height - inset * 2 + stroke)
        val fillH = inner.height * ((level ?: 0.0).coerceIn(0.0, 100.0) / 100.0).toFloat()
        if (fillH > 0f) {
            drawRoundRect(
                c,
                Offset(stroke / 2 + inset - stroke / 2, top + inset - stroke / 2 + inner.height - fillH),
                Size(inner.width, fillH),
                CornerRadius(3.dp.toPx()),
            )
        }
    }
}

/**
 * The day's level by quarter-hour, midnight to midnight, on a fixed 0–100 scale: filled
 * with the level's colour (green high → red low), sleep shaded behind, a dot at the
 * latest level, and optional hour labels.
 */
@Composable
fun BatteryChart(
    b: JSONObject,
    modifier: Modifier = Modifier,
    height: Dp = 96.dp,
    hours: Boolean = false,
    activity: Boolean = false,
    checkins: List<Pair<Double, Double>> = emptyList(),
) {
    val levels = b.levels()
    val sleep = b.ranges("sleep_ranges")
    val off = b.ranges("off_ranges")
    val active = if (activity) b.ranges("active_ranges") else emptyList()
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(height)) {
            val w = size.width
            val h = size.height
            val step = w / 96f
            val x = { i: Int -> step * i + step / 2 }
            val y = { v: Double -> h - (v.coerceIn(0.0, 100.0) / 100.0 * h).toFloat() }
            for (r in sleep) {
                drawRect(Palette.Sleep.copy(alpha = 0.12f), Offset(step * r.first, 0f), Size(step * (r.last + 1 - r.first), h))
            }
            // no readings: faint stripes, no line
            for (r in off) {
                val x0 = step * r.first
                val x1 = step * (r.last + 1)
                clipRect(x0, 0f, x1, h) {
                    var sx = x0 - h
                    while (sx < x1) {
                        drawLine(Palette.TextFaint.copy(alpha = 0.18f), Offset(sx, h), Offset(sx + h, 0f), strokeWidth = 1.5f)
                        sx += 9.dp.toPx()
                    }
                }
            }
            for (g in listOf(25.0, 50.0, 75.0)) {
                drawLine(
                    Palette.Line,
                    Offset(0f, y(g)),
                    Offset(w, y(g)),
                    strokeWidth = 1f,
                    pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 6f)),
                )
            }
            val latest = levels.lastOrNull { it != null }
            val top = levels.filterNotNull().maxOrNull()?.let(y) ?: 0f
            val fill = Brush.verticalGradient(
                0f to energyColor(latest).copy(alpha = 0.30f),
                1f to energyColor(latest).copy(alpha = 0.0f),
                startY = top,
                endY = h,
            )
            val stroke = Brush.verticalGradient(*levelStops, startY = 0f, endY = h)
            var start = -1
            fun flush(end: Int) {
                if (start < 0 || end <= start) return
                val line = Path()
                val area = Path()
                line.moveTo(x(start), y(levels[start]!!))
                area.moveTo(x(start), h)
                area.lineTo(x(start), y(levels[start]!!))
                for (i in start + 1..end) {
                    val v = levels[i] ?: break
                    line.lineTo(x(i), y(v))
                    area.lineTo(x(i), y(v))
                }
                area.lineTo(x(end), h)
                area.close()
                drawPath(area, fill)
                drawPath(line, stroke, style = Stroke(width = 2.5.dp.toPx(), cap = StrokeCap.Round))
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
            // activity along the bottom edge
            for (r in active) {
                drawRoundRect(
                    Palette.Activity,
                    Offset(step * r.first, h - 4.dp.toPx()),
                    Size(step * (r.last + 1 - r.first), 4.dp.toPx()),
                    CornerRadius(2.dp.toPx()),
                )
            }
            // your energy check-ins (1–5 drawn on the same 0–100 scale)
            for ((hour, value) in checkins) {
                val c = Offset((hour / 24.0 * w).toFloat(), y((value - 1) * 25.0))
                drawCircle(Palette.Bg, 5.5.dp.toPx(), c)
                drawCircle(Palette.Text, 4.dp.toPx(), c, style = Stroke(width = 2.dp.toPx()))
            }
            // the latest level
            levels.indexOfLast { it != null }.takeIf { it >= 0 }?.let { i ->
                val v = levels[i]!!
                drawCircle(Palette.Bg, 6.dp.toPx(), Offset(x(i), y(v)))
                drawCircle(energyColor(v), 4.dp.toPx(), Offset(x(i), y(v)))
            }
        }
        if (hours) {
            Row(Modifier.fillMaxWidth().padding(top = 6.dp)) {
                listOf("12a", "6a", "12p", "6p", "12a").forEachIndexed { i, label ->
                    Text(
                        label,
                        style = MaterialTheme.typography.labelSmall,
                        color = Palette.TextFaint,
                        modifier = Modifier.weight(1f),
                        textAlign = when (i) {
                            0 -> TextAlign.Start
                            4 -> TextAlign.End
                            else -> TextAlign.Center
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun Chip(text: String, color: Color) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = color,
        modifier = Modifier
            .clip(RoundedCornerShape(10.dp))
            .background(color.copy(alpha = 0.12f))
            .padding(horizontal = 8.dp, vertical = 3.dp),
    )
}

@Composable
private fun LegendDot(color: Color, label: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).clip(RoundedCornerShape(2.dp)).background(color))
        Text("  $label", style = MaterialTheme.typography.labelSmall, color = Palette.TextDim)
    }
}

// ── Today card ───────────────────────────────────────────────────────────────

@Composable
fun BodyBatteryCard(nav: Nav, day: DayView, view: AppView) {
    val b = battery(day) ?: return
    val level = shownLevel(day, view)
    val any = hasLevels(b)
    SectionTitle("Body battery", action = "Details") { nav.push(Screen.BodyBattery) }
    Card(onClick = { nav.push(Screen.BodyBattery) }) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            BatteryGlyph(level)
            Spacer(Modifier.width(12.dp))
            Text(level?.let { "${it.toInt()}" } ?: "—", fontSize = 40.sp, fontWeight = FontWeight.Light, color = Palette.Text)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(if (level == null) "No reading" else energyWord(level), style = MaterialTheme.typography.titleSmall, color = energyColor(level))
                Text(levelCaption(day, view), style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
            }
            if (any) {
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Chip("${signed(charged(b))} charged", Palette.Good)
                    Chip("${signed(b.num("drained")?.let { -it })} drained", Palette.Activity)
                }
            }
        }
        if (any) BatteryChart(b, Modifier.padding(top = 12.dp), height = 64.dp)
    }
}

// ── detail screen ────────────────────────────────────────────────────────────

/** One plain sentence on what shaped the day. */
private fun insight(b: JSONObject, isToday: Boolean): String {
    if (!hasLevels(b)) {
        return "There's no level without readings. It starts again from the next night you wear your ring: a full night's readings decide most of the morning level."
    }
    val night = b.num("night_charge")
    val drains = listOf(
        "activity" to (b.num("drained_activity") ?: 0.0),
        "stress" to (b.num("drained_stress") ?: 0.0),
        "just being awake" to (b.num("drained_awake") ?: 0.0),
    ).maxByOrNull { it.second }
    val first = when {
        night == null -> null
        night >= 50 -> "A strong night: sleep added ${night.toInt()}."
        night >= 25 -> "Sleep added ${night.toInt()}."
        else -> "A light recharge overnight: only ${night.toInt().coerceAtLeast(0)}."
    }
    val second = drains?.takeIf { it.second >= 5 }?.let { (what, v) ->
        if (isToday) "So far ${what} has used the most (${v.toInt()})." else "${what.replaceFirstChar { it.uppercase() }} used the most (${v.toInt()})."
    }
    return listOfNotNull(first, second).joinToString(" ").ifBlank { "Not enough of the day yet to say much." }
}

@Composable
fun BodyBatteryScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val b = battery(day)
    var showHow by remember { mutableStateOf(false) }
    DetailScaffold("Body battery", onBack = { nav.pop() }) {
        if (day == null || b == null) {
            item { Note("No body battery for this day yet: it needs a night of sleep and the day's activity.", Modifier.padding(vertical = 12.dp)) }
            return@DetailScaffold
        }
        val level = shownLevel(day, view)
        item {
            Text(Fmt.dayTitle(day.ymd), style = MaterialTheme.typography.titleMedium, color = Palette.TextDim, modifier = Modifier.padding(top = 4.dp))
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 8.dp)) {
                BatteryGlyph(level, width = 30.dp, height = 54.dp)
                Spacer(Modifier.width(14.dp))
                Text(level?.let { "${it.toInt()}" } ?: "—", fontSize = 60.sp, fontWeight = FontWeight.Light)
                Spacer(Modifier.width(12.dp))
                Column {
                    Text(if (level == null) "No reading" else energyWord(level), style = MaterialTheme.typography.titleMedium, color = energyColor(level))
                    Text(levelCaption(day, view), style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
                }
            }
            Text(insight(b, day.isToday), style = MaterialTheme.typography.bodyLarge, color = Palette.Text)
            nightNote(b)?.let { Note(it) }
            when {
                b.bool("restarted") -> Note("Started again last night after a stretch with no readings. The evening level before it is a typical one, so the morning figure can be a few points off.")
                b.bool("settling") -> Note("First night: it started from a typical evening level, so the morning figure can be a few points off.")
            }
        }
        item {
            Spacer(Modifier.height(12.dp))
            Card {
                val timeline = day.stress?.timeline.orEmpty()
                val hasStress = timeline.any { it != null }
                val marks = checkins(view, day.ymd)
                BatteryChart(b, height = 150.dp, hours = !hasStress, activity = true, checkins = marks)
                if (hasStress) {
                    Spacer(Modifier.height(8.dp))
                    StressStrip(timeline)
                }
                Spacer(Modifier.height(10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    LegendDot(Palette.Sleep.copy(alpha = 0.5f), "Sleep")
                    LegendDot(Palette.Activity, "Activity")
                    if (timeline.any { it != null }) LegendDot(Palette.Stressed, "Stress")
                    if (b.ranges("off_ranges").isNotEmpty()) LegendDot(Palette.TextFaint.copy(alpha = 0.4f), "No readings")
                    if (marks.isNotEmpty()) LegendDot(Palette.Text, "Check-ins")
                }
            }
        }
        if (day.isToday) item {
            Spacer(Modifier.height(12.dp))
            EnergyCheckIn(view)
        }
        if (hasLevels(b)) item {
            Spacer(Modifier.height(12.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.weight(1f)) {
                    Card {
                        Text("Charged", style = MaterialTheme.typography.labelMedium, color = Palette.TextDim)
                        Text(signed(charged(b)), fontSize = 30.sp, fontWeight = FontWeight.Light, color = Palette.Good)
                        val before = b.num("before_sleep")
                        val wake = b.num("wake")
                        Note(
                            if (before != null && wake != null) "Overnight ${before.toInt()} → ${wake.toInt()}"
                            else "Sleep ${signed(b.num("charged_sleep"))}",
                        )
                        if ((b.num("charged_rest") ?: 0.0) >= 1) Note("Restored moments ${signed(b.num("charged_rest"))}")
                    }
                }
                Box(Modifier.weight(1f)) {
                    Card {
                        Text("Drained", style = MaterialTheme.typography.labelMedium, color = Palette.TextDim)
                        Text(signed(b.num("drained")?.let { -it }), fontSize = 30.sp, fontWeight = FontWeight.Light, color = Palette.Activity)
                        DrainBar(b)
                    }
                }
            }
        }
        item {
            val week = view?.days.orEmpty().take(7).reversed()
            if (week.count { battery(it) != null } >= 2) {
                SectionTitle("This week")
                Card { WeekRanges(week, selected = day.ymd) { ymd -> nav.dayIndex = view?.days?.indexOfFirst { it.ymd == ymd }?.coerceAtLeast(0) ?: 0 } }
            }
        }
        item {
            Spacer(Modifier.height(12.dp))
            Card(onClick = { showHow = !showHow }) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("How it's worked out", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                    Text(if (showHow) "Hide" else "Show", style = MaterialTheme.typography.labelLarge, color = Palette.Readiness)
                }
                AnimatedVisibility(showHow) {
                    Column(Modifier.padding(top = 8.dp)) {
                        Note("Sleep refills it, every hour asleep counting. How much a night counts comes from its first four hours: heart rate and HRV against the same hours of your last 28 nights (between 60 % and 125 % of a typical night).")
                        Note("Stress drains it: about 10 an hour when stressed, 3 when engaged; restored moments give a little back.")
                        Note("Activity drains it: about 7 an hour at a brisk walk, 20 at a run. Being awake costs a little too.")
                        Note("It carries over from one day to the next, and only moves on readings from your ring. While it's off there's no level; a short break (under 3 hours) costs what being awake would, and after a longer one it starts again from the next night you wear it.")
                        Note("A night with many breathing disturbances, a raised temperature or faster breathing than usual charges less.")
                        Note(tuningNote(view))
                        Spacer(Modifier.height(6.dp))
                        Note("Garmin's formula isn't public, so this is the app's own. Oura has no body battery to check it against, so your check-ins are the real test.")
                        if (Repository.prefs.cloud) {
                            Note("Oura shares only each day's stressed and restored minutes, so the moments are placed from your heart rate while you're still.")
                        }
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

/** What drained the day, as one stacked bar with the amounts underneath. */
@Composable
private fun DrainBar(b: JSONObject) {
    val parts = listOf(
        Triple("Activity", b.num("drained_activity") ?: 0.0, Palette.Activity),
        Triple(if (b.bool("has_stress")) "Stress" else "Awake", if (b.bool("has_stress")) b.num("drained_stress") ?: 0.0 else b.num("drained_awake") ?: 0.0, if (b.bool("has_stress")) Palette.Stressed else Palette.TextDim),
        Triple("Awake", if (b.bool("has_stress")) b.num("drained_awake") ?: 0.0 else 0.0, Palette.TextDim),
    ).filter { it.second >= 0.5 }
    val total = parts.sumOf { it.second }.coerceAtLeast(1.0)
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp).height(8.dp).clip(RoundedCornerShape(4.dp)).background(Palette.Line)) {
        for ((_, v, c) in parts) {
            Box(Modifier.weight((v / total).toFloat().coerceAtLeast(0.01f)).fillMaxHeight().background(c))
        }
    }
    for ((label, v, c) in parts) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(c))
            Text("  $label ${v.toInt()}", style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
        }
    }
}

/** Seven days: each column runs from the day's low to its high, with the level on waking. */
@Composable
private fun WeekRanges(days: List<DayView>, selected: String, onPick: (String) -> Unit) {
    Row(Modifier.fillMaxWidth().height(130.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        for (d in days) {
            val b = battery(d)
            val high = b?.num("high")
            val low = b?.num("low")
            val wake = b?.num("wake")
            val isSel = d.ymd == selected
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (isSel) Palette.SurfaceHi else Color.Transparent)
                    .clickable { onPick(d.ymd) }
                    .padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Canvas(Modifier.weight(1f).width(14.dp)) {
                    val h = size.height
                    val y = { v: Double -> h - (v.coerceIn(0.0, 100.0) / 100.0 * h).toFloat() }
                    drawRoundRect(Palette.Line, Offset.Zero, Size(size.width, h), CornerRadius(size.width / 2))
                    if (high != null && low != null) {
                        drawRoundRect(
                            Brush.verticalGradient(*levelStops, startY = 0f, endY = h),
                            Offset(0f, y(high)),
                            Size(size.width, (y(low) - y(high)).coerceAtLeast(size.width)),
                            CornerRadius(size.width / 2),
                        )
                    }
                    if (wake != null) {
                        drawCircle(Palette.Bg, size.width * 0.42f, Offset(size.width / 2, y(wake)))
                        drawCircle(Palette.Text, size.width * 0.28f, Offset(size.width / 2, y(wake)))
                    }
                }
                Spacer(Modifier.height(6.dp))
                Text(
                    weekday(d.ymd),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (isSel) Palette.Text else Palette.TextFaint,
                    fontWeight = if (isSel) FontWeight.SemiBold else FontWeight.Normal,
                )
            }
        }
    }
    Note("Each bar runs from the day's low to its high; the dot is where you woke up.")
}

private val ENERGY_WORDS = listOf("Exhausted", "Tired", "OK", "Good", "Great")

/** Your check-ins on a day: (local hour, rating 1–5). */
private fun checkins(view: AppView?, ymd: String): List<Pair<Double, Double>> {
    val a = view?.j?.optJSONObject("energy")?.optJSONArray("checkins") ?: return emptyList()
    return (0 until a.length()).mapNotNull { i ->
        a.optJSONObject(i)?.takeIf { it.optString("ymd") == ymd }?.let { it.optDouble("hour") to it.optDouble("value") }
    }
}

/** Where the fitting to your check-ins stands, in a sentence. */
private fun tuningNote(view: AppView?): String {
    val e = view?.j?.optJSONObject("energy")
    val all = e?.optJSONArray("checkins")?.length() ?: 0
    val need = e?.optInt("min_checkins", 14) ?: 14
    val days = e?.optInt("min_days", 7) ?: 7
    val t = e?.optJSONObject("tuning")
    val n = t?.optInt("n", 0) ?: 0
    val r = t?.num("r")
    val r0 = t?.num("default_r")
    return when {
        t != null && t.bool("used") ->
            "Tuned to your $n energy check-ins: its level now follows them at r = ${"%.2f".format(r)}, against ${"%.2f".format(r0)} for the built-in settings."
        t != null && t.num("mae") != null ->
            "Your $n energy check-ins fit the built-in settings best${r0?.let { " (r = ${"%.2f".format(it)})" } ?: ""}, so it's unchanged."
        else -> "Log how your energy feels a couple of times a day: after $need check-ins over $days days it tunes itself to you ($all so far)."
    }
}

/** One tap to say how your energy feels right now (1–5), and today's check-ins. */
@Composable
fun EnergyCheckIn(view: AppView?) {
    val scope = rememberCoroutineScope()
    val e = view?.j?.optJSONObject("energy")
    val today = view?.days?.firstOrNull { it.isToday }?.ymd
    val list = e?.optJSONArray("checkins")
    val mine = (0 until (list?.length() ?: 0)).mapNotNull { i -> list?.optJSONObject(i)?.takeIf { it.optString("ymd") == today } }
    Card {
        Text("How's your energy right now?", style = MaterialTheme.typography.titleSmall)
        Spacer(Modifier.height(10.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (v in 1..5) {
                val c = energyColor((v - 1) * 25.0)
                Column(
                    Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(12.dp))
                        .background(c.copy(alpha = 0.16f))
                        .clickable { scope.launch { Actions.addMeasure("energy", v.toDouble()) } }
                        .padding(vertical = 10.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text("$v", style = MaterialTheme.typography.titleMedium, color = c)
                    Text(ENERGY_WORDS[v - 1], style = MaterialTheme.typography.labelSmall, color = Palette.TextDim, maxLines = 1)
                }
            }
        }
        if (mine.isNotEmpty()) {
            Spacer(Modifier.height(8.dp))
            Note(
                "Today: " + mine.joinToString(" · ") { c ->
                    Fmt.clock(c.optDouble("unix")) + " " + ENERGY_WORDS[(c.optDouble("value").toInt() - 1).coerceIn(0, 4)]
                },
            )
        }
        Spacer(Modifier.height(4.dp))
        Note(tuningNote(view))
    }
}

/** How much last night counted and why, when it was notably more or less than typical. */
private fun nightNote(b: JSONObject): String? {
    val n = b.optJSONObject("night") ?: return null
    val counted = n.num("counted_pct") ?: return null
    if (counted in 95.0..105.0) return null
    val hr = n.num("early_hr_vs_usual")
    val hrv = n.num("early_hrv_vs_usual_pct")
    val why = buildList {
        if (hr != null && kotlin.math.abs(hr) >= 2) add("heart rate in the first hours ${if (hr > 0) "%.0f bpm above".format(hr) else "%.0f bpm below".format(-hr)} your usual")
        if (hrv != null && kotlin.math.abs(hrv) >= 8) add("HRV ${if (hrv > 0) "%.0f%% higher".format(hrv) else "%.0f%% lower".format(-hrv)}")
        if ((n.num("other_pct") ?: 100.0) < 97) add("breathing disturbances, temperature or breathing rate")
    }
    return "Last night counted as ${counted.toInt()}% of a typical night" + (if (why.isEmpty()) "." else ": " + why.joinToString(", ") + ".")
}
