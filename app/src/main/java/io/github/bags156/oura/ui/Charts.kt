@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import org.json.JSONObject

/** The big score dial. */
@Composable
fun ScoreRing(score: Int?, color: Color, label: String, size: Dp = 96.dp, sublabel: String? = null) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(size), contentAlignment = Alignment.Center) {
            Canvas(Modifier.size(size)) {
                val stroke = this.size.minDimension * 0.075f
                val inset = stroke / 2
                val arcSize = Size(this.size.width - stroke, this.size.height - stroke)
                drawArc(
                    color = Palette.Line,
                    startAngle = 135f, sweepAngle = 270f, useCenter = false,
                    topLeft = Offset(inset, inset), size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round),
                )
                if (score != null) {
                    drawArc(
                        color = color,
                        startAngle = 135f, sweepAngle = 270f * (score.coerceIn(0, 100) / 100f), useCenter = false,
                        topLeft = Offset(inset, inset), size = arcSize,
                        style = Stroke(width = stroke, cap = StrokeCap.Round),
                    )
                }
            }
            Text(
                score?.toString() ?: "—",
                fontSize = (size.value * 0.32f).sp,
                fontWeight = FontWeight.Light,
                color = Palette.Text,
            )
        }
        Text(label, style = MaterialTheme.typography.labelSmall, color = Palette.TextDim, modifier = Modifier.padding(top = 2.dp))
        if (sublabel != null) Text(sublabel, style = MaterialTheme.typography.bodySmall, color = Palette.TextFaint)
    }
}

fun stageColor(code: Int): Color = when (code) {
    1 -> Palette.Deep
    2 -> Palette.Light
    3 -> Palette.Rem
    4 -> Palette.Awake
    else -> Palette.Line
}

/** Oura-style hypnogram from 5-minute stage codes (1 deep, 2 light, 3 REM, 4 awake). */
@Composable
fun Hypnogram(stages: List<Int>, modifier: Modifier = Modifier, height: Dp = 120.dp) {
    Row(modifier.fillMaxWidth().height(height)) {
        Column(Modifier.width(44.dp).height(height), verticalArrangement = Arrangement.SpaceAround) {
            for (l in listOf("Awake", "REM", "Light", "Deep")) {
                Text(l, style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
            }
        }
        Canvas(Modifier.weight(1f).height(height)) {
            if (stages.isEmpty()) return@Canvas
            val rowH = this.size.height / 4f
            val w = this.size.width / stages.size
            fun rowOf(c: Int) = when (c) { 4 -> 0; 3 -> 1; 2 -> 2; 1 -> 3; else -> -1 }
            for (r in 0..3) {
                drawLine(Palette.Line, Offset(0f, rowH * r + rowH / 2), Offset(this.size.width, rowH * r + rowH / 2), strokeWidth = 1f)
            }
            // one block per run of the same stage (no seams between 5-minute cells)
            var prevRow = -1
            var i = 0
            while (i < stages.size) {
                val c = stages[i]
                var j = i
                while (j + 1 < stages.size && stages[j + 1] == c) j++
                val r = rowOf(c)
                if (r >= 0) {
                    drawRoundRect(
                        color = stageColor(c),
                        topLeft = Offset(i * w, rowH * r + rowH * 0.18f),
                        size = Size((j - i + 1) * w, rowH * 0.64f),
                        cornerRadius = CornerRadius(4f, 4f),
                    )
                    if (prevRow >= 0 && prevRow != r) {
                        drawLine(stageColor(c).copy(alpha = 0.5f), Offset(i * w, rowH * prevRow + rowH / 2), Offset(i * w, rowH * r + rowH / 2), strokeWidth = 1.5f)
                    }
                    prevRow = r
                } else {
                    prevRow = -1
                }
                i = j + 1
            }
        }
    }
}

/** Proportional bar of stage durations. */
@Composable
fun StageBar(deep: Double, light: Double, rem: Double, awake: Double, modifier: Modifier = Modifier) {
    val total = (deep + light + rem + awake).takeIf { it > 0 } ?: return
    Canvas(modifier.fillMaxWidth().height(10.dp)) {
        var x = 0f
        for ((v, c) in listOf(awake to Palette.Awake, rem to Palette.Rem, light to Palette.Light, deep to Palette.Deep)) {
            val w = (v / total * this.size.width).toFloat()
            drawRect(c, Offset(x, 0f), Size(w, this.size.height))
            x += w
        }
    }
}

/** A plain line chart over (x, y) points, x ascending. */
@Composable
fun LineChart(
    points: List<Pair<Double, Double>>,
    color: Color,
    modifier: Modifier = Modifier,
    height: Dp = 110.dp,
    minY: Double? = null,
    maxY: Double? = null,
    baseline: Double? = null,
    dots: Boolean = false,
) {
    Canvas(modifier.fillMaxWidth().height(height)) {
        if (points.size < 2) return@Canvas
        val xs = points.map { it.first }
        val ys = points.map { it.second }
        val x0 = xs.min()
        val x1 = xs.max().let { if (it == x0) x0 + 1 else it }
        var y0 = minY ?: ys.min()
        var y1 = maxY ?: ys.max()
        if (y1 - y0 < 1e-6) { y0 -= 1; y1 += 1 }
        val pad = (y1 - y0) * 0.08
        y0 -= pad; y1 += pad
        fun px(x: Double) = ((x - x0) / (x1 - x0) * this.size.width).toFloat()
        fun py(y: Double) = (this.size.height - (y - y0) / (y1 - y0) * this.size.height).toFloat()
        baseline?.let {
            val y = py(it)
            drawLine(Palette.TextFaint, Offset(0f, y), Offset(this.size.width, y), strokeWidth = 1.5f,
                pathEffect = PathEffect.dashPathEffect(floatArrayOf(8f, 8f)))
        }
        val path = Path()
        points.forEachIndexed { i, (x, y) -> if (i == 0) path.moveTo(px(x), py(y)) else path.lineTo(px(x), py(y)) }
        drawPath(path, color, style = Stroke(width = 4f, cap = StrokeCap.Round))
        if (dots) points.forEach { (x, y) -> drawCircle(color, radius = 5f, center = Offset(px(x), py(y))) }
    }
}

/** 24 hourly heart-rate ranges (low–high) with a median tick. */
@Composable
fun HourBars(hours: List<JSONObject>, modifier: Modifier = Modifier, height: Dp = 120.dp) {
    val valid = hours.filter { it.num("low") != null && it.num("high") != null }
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(height)) {
            if (valid.isEmpty()) return@Canvas
            val lo = valid.minOf { it.num("low")!! } - 5
            val hi = valid.maxOf { it.num("high")!! } + 5
            val slot = this.size.width / 24f
            fun py(v: Double) = (this.size.height - (v - lo) / (hi - lo) * this.size.height).toFloat()
            for (h in valid) {
                val hour = h.int("hour") ?: continue
                val x = hour * slot + slot * 0.2f
                val top = py(h.num("high")!!)
                val bottom = py(h.num("low")!!)
                drawRoundRect(Palette.Heart.copy(alpha = 0.35f), Offset(x, top), Size(slot * 0.6f, (bottom - top).coerceAtLeast(3f)), CornerRadius(4f, 4f))
                h.num("median")?.let {
                    val y = py(it)
                    drawLine(Palette.Heart, Offset(x, y), Offset(x + slot * 0.6f, y), strokeWidth = 4f)
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            for (l in listOf("12a", "6a", "12p", "6p", "12a")) Text(l, style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
    }
}

/** 96 quarter-hours of MET, colored by intensity. */
@Composable
fun MetBars(met15: List<Double?>, modifier: Modifier = Modifier, height: Dp = 90.dp) {
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(height)) {
            if (met15.isEmpty()) return@Canvas
            val w = this.size.width / 96f
            val maxMet = (met15.filterNotNull().maxOrNull() ?: 3.0).coerceAtLeast(3.0)
            met15.forEachIndexed { i, m ->
                if (m == null) return@forEachIndexed
                val h = ((m - 0.9).coerceAtLeast(0.05) / (maxMet - 0.9) * this.size.height).toFloat()
                val c = when {
                    m >= 6.0 -> Palette.Activity
                    m >= 3.0 -> Palette.Activity.copy(alpha = 0.75f)
                    m >= 1.5 -> Palette.Activity.copy(alpha = 0.4f)
                    else -> Palette.Line
                }
                drawRect(c, Offset(i * w, this.size.height - h), Size(w * 0.8f, h))
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            for (l in listOf("12a", "6a", "12p", "6p", "12a")) Text(l, style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
    }
}

fun stressColor(s: String?): Color = when (s) {
    "stressed" -> Palette.Stressed
    "engaged" -> Palette.Engaged
    "relaxed" -> Palette.Relaxed
    "restored" -> Palette.Restored
    else -> Palette.Line.copy(alpha = 0.4f)
}

/** Daytime stress by hour: each block is the hour's most common state. */
@Composable
fun StressStrip(timeline: List<String?>, modifier: Modifier = Modifier) {
    val hours: List<String?> = (0 until 24).map { h ->
        timeline.drop(h * 4).take(4).filterNotNull().groupingBy { it }.eachCount().maxByOrNull { it.value }?.key
    }
    Column(modifier) {
        Canvas(Modifier.fillMaxWidth().height(30.dp)) {
            val w = this.size.width / 24f
            hours.forEachIndexed { i, s ->
                drawRoundRect(
                    stressColor(s),
                    Offset(i * w + 1.5f, if (s == null) this.size.height * 0.42f else 0f),
                    Size(w - 3f, if (s == null) this.size.height * 0.16f else this.size.height),
                    CornerRadius(5f, 5f),
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 2.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            for (l in listOf("12a", "6a", "12p", "6p", "12a")) Text(l, style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
    }
}

@Composable
fun StressLegend() {
    Legend("Stressed" to Palette.Stressed, "Engaged" to Palette.Engaged, "Relaxed" to Palette.Relaxed, "Restored" to Palette.Restored)
}

/** A daily-trend chart: values by date with the period average dashed. */
@Composable
fun TrendChart(
    values: List<Pair<String, Double>>,
    color: Color,
    modifier: Modifier = Modifier,
    height: Dp = 160.dp,
    format: (Double) -> String = { kotlin.math.round(it).toInt().toString() },
) {
    if (values.size < 2) {
        Text("Not enough data yet", color = Palette.TextFaint, modifier = modifier.padding(vertical = 24.dp), textAlign = TextAlign.Center)
        return
    }
    val pts = values.mapIndexed { i, (_, v) -> i.toDouble() to v }
    val lo = values.minOf { it.second }
    val hi = values.maxOf { it.second }
    Column(modifier) {
        Row(Modifier.fillMaxWidth()) {
            Text("high ${format(hi)}", style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint, modifier = Modifier.weight(1f))
            Text("avg ${format(values.map { it.second }.average())}", style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
        LineChart(pts, color, height = height, baseline = values.map { it.second }.average(), dots = values.size <= 31)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(Fmt.shortDate(values.first().first), style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
            Text("low ${format(lo)}", style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
            Text(Fmt.shortDate(values.last().first), style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
    }
}

/** The app mark: a ring band with its sensor dot. */
@Composable
fun RingMark(size: Dp = 72.dp) {
    Canvas(Modifier.size(size)) {
        val stroke = this.size.minDimension * 0.14f
        drawCircle(Palette.Text, radius = (this.size.minDimension - stroke) / 2, style = Stroke(width = stroke))
        drawCircle(Palette.Activity, radius = stroke * 0.42f, center = Offset(this.size.width / 2, this.size.height - stroke / 2))
    }
}

/** Thin horizontal score bar for a contributor. */
@Composable
fun ScoreBar(score: Int?, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier.fillMaxWidth().height(4.dp)) {
        drawRoundRect(Palette.Line, size = this.size, cornerRadius = CornerRadius(4f, 4f))
        if (score != null) {
            drawRoundRect(color, size = Size(this.size.width * score.coerceIn(0, 100) / 100f, this.size.height), cornerRadius = CornerRadius(4f, 4f))
        }
    }
}
