@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.obj
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.str
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import org.json.JSONObject

fun radarLabel(status: String?): String = when (status) {
    "attention" -> "Worth attention"
    "watch" -> "Worth watching"
    "ok" -> "No signs"
    else -> "Learning"
}

fun radarColor(status: String?): Color = when (status) {
    "attention" -> Palette.Bad
    "watch" -> Palette.Warn
    "ok" -> Palette.Good
    else -> Palette.TextDim
}

/** A small "Experimental" marker for estimates that haven't been checked against a reference. */
@Composable
fun ExperimentalTag(modifier: Modifier = Modifier) {
    Text(
        "Experimental",
        style = MaterialTheme.typography.labelSmall,
        color = Palette.Warn,
        modifier = modifier
            .border(1.dp, Palette.Warn.copy(alpha = 0.6f), RoundedCornerShape(6.dp))
            .padding(horizontal = 6.dp, vertical = 2.dp),
    )
}

/** "34–44" for the app's range, or Oura's single value. */
fun cardioAgeText(c: JSONObject?): String {
    val lo = c.num("low")
    val hi = c.num("high")
    return if (lo != null && hi != null) "${Fmt.int(lo)}–${Fmt.int(hi)}" else Fmt.int(c.num("age"))
}

/** The Health tab's Health Radar card. */
@Composable
fun HealthRadarCard(nav: Nav, view: AppView) {
    val r = view.j.obj("health_radar") ?: return
    SectionTitle("Health Radar", action = "Details") { nav.push(Screen.HealthRadar) }
    Card(onClick = { nav.push(Screen.HealthRadar) }) {
        Text(r.str("headline") ?: "Still learning your baselines", style = MaterialTheme.typography.titleMedium, color = radarColor(r.str("status")))
        Spacer(Modifier.height(8.dp))
        RadarRow("Short-term strain", r.obj("strain").str("status"))
        RadarRow("Nighttime breathing", r.obj("breathing").str("status"))
        RadarRow("Heart strain", r.obj("heart").str("status"))
    }
}

@Composable
private fun RadarRow(label: String, status: String?) {
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.width(10.dp).height(10.dp)) { drawCircle(radarColor(status)) }
        Spacer(Modifier.width(10.dp))
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Text(radarLabel(status), style = MaterialTheme.typography.bodySmall, color = radarColor(status))
    }
}

@Composable
fun HealthRadarScreen(nav: Nav, view: AppView?) {
    val r = view?.j?.obj("health_radar")
    val scope = rememberCoroutineScope()
    var addBp by remember { mutableStateOf(false) }
    DetailScaffold("Health Radar", onBack = { nav.pop() }) {
        item {
            Text(r.str("headline") ?: "Still learning your baselines", style = MaterialTheme.typography.headlineSmall, color = radarColor(r.str("status")), modifier = Modifier.padding(vertical = 10.dp))
            Note("A long-term look at your strain, breathing and heart against your own history. It flags patterns worth watching; it doesn't diagnose anything.")
        }
        // short-term strain
        item {
            val s = r.obj("strain")
            SectionTitle("Short-term strain", action = "Details") { nav.push(Screen.Symptoms) }
            Card(onClick = { nav.push(Screen.Symptoms) }) {
                Text(if (s.bool("available")) symptomLabel(s.str("symptom_status") ?: "") else "Learning your baselines", style = MaterialTheme.typography.titleMedium, color = radarColor(s.str("status")))
                Note("Temperature, resting heart rate and HRV over the last few nights, from the symptom radar.")
            }
        }
        // nighttime breathing
        item {
            val b = r.obj("breathing")
            Row(verticalAlignment = Alignment.CenterVertically) {
                SectionTitle("Nighttime breathing", Modifier.weight(1f))
                if (b.bool("experimental")) ExperimentalTag(Modifier.padding(top = 10.dp))
            }
            Card {
                if (!b.bool("available")) {
                    Text("Learning", style = MaterialTheme.typography.titleMedium)
                    Note("Needs 7 nights of breathing data in the last 30 days (${b.num("nights")?.toInt() ?: 0} so far). With your ring paired directly, it reads your overnight heartbeat and blood oxygen.")
                    return@Card
                }
                Row(verticalAlignment = Alignment.Bottom) {
                    Text(Fmt.one(b.num("median")), style = MaterialTheme.typography.headlineMedium, color = radarColor(b.str("status")))
                    Text("  disturbances an hour, typical night", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
                }
                Text("${b.str("band")} · ${radarLabel(b.str("status"))}", style = MaterialTheme.typography.bodyMedium, color = radarColor(b.str("status")))
                Spacer(Modifier.height(10.dp))
                NightBars(b.arr("series")?.let { a -> (0 until a.length()).mapNotNull { a.optJSONArray(it)?.optDouble(1)?.takeIf { v -> !v.isNaN() } } } ?: emptyList())
                Spacer(Modifier.height(6.dp))
                KeyValue("Nights over 15 an hour", "${b.num("frequent_nights")?.toInt() ?: 0} of ${b.num("nights")?.toInt() ?: 0}")
                b.str("trend")?.let { KeyValue("Compared with the two months before", it.replaceFirstChar { c -> c.uppercase() }) }
                Note(b.str("summary") ?: "")
                Note(
                    when {
                        !b.bool("estimated") -> "Oura's breathing disturbance index from your history."
                        b.bool("anchored") -> "This app's estimate from heart-rate surges and oxygen dips overnight, scaled to your Oura history's typical level. It hasn't been checked against a sleep study, so watch the direction more than the exact number."
                        else -> "This app's estimate from heart-rate surges and oxygen dips overnight. It hasn't been checked against a sleep study, and it gets scaled to your Oura history after 10 nights if you have one. Watch the direction more than the exact number."
                    },
                )
            }
        }
        // heart strain
        item {
            val h = r.obj("heart")
            SectionTitle("Heart strain", action = "Add reading") { addBp = true }
            Card {
                if (!h.bool("available")) {
                    Text("Learning", style = MaterialTheme.typography.titleMedium)
                    Note("Needs about six weeks of nights, or a few blood-pressure readings from a cuff.")
                } else {
                    Text(radarLabel(h.str("status")), style = MaterialTheme.typography.titleMedium, color = radarColor(h.str("status")))
                    Spacer(Modifier.height(6.dp))
                    h.num("rhr_delta")?.let { d ->
                        KeyValue("Resting heart rate vs. your usual", (if (d > 0) "+" else "") + Fmt.one(d, " bpm"), valueColor = if (d >= 3) Palette.Warn else Palette.Text)
                    }
                    h.num("hrv_pct")?.let { p ->
                        KeyValue("HRV vs. your usual", (if (p > 0) "+" else "") + Fmt.int(p, "%"), valueColor = if (p <= -15) Palette.Warn else Palette.Text)
                    }
                    h.obj("bp")?.let { bp ->
                        KeyValue(
                            "Cuff average, 30 days (${bp.num("readings")?.toInt() ?: 0})",
                            "${Fmt.int(bp.num("avg_sys"))}/${Fmt.int(bp.num("avg_dia"))} · ${bp.str("label")}",
                            valueColor = when (bp.str("category")) {
                                "stage2" -> Palette.Bad
                                "stage1", "elevated" -> Palette.Warn
                                else -> Palette.Text
                            },
                        )
                        if (bp.bool("severe")) {
                            Banner("A reading of 180/120 or higher. Measure again after resting 5 minutes; with chest pain, shortness of breath, weakness or trouble speaking, call 911.", Palette.Bad)
                        }
                    }
                    for (sig in h.arr("signals")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()) Note("• $sig")
                    Note(h.str("summary") ?: "")
                }
                Note("Cuff readings: sit quietly for 5 minutes, then take two readings a minute apart. A week of morning and evening readings gives the clearest picture.")
            }
        }
        // readings
        val readings = view?.j?.arr("blood_pressure").objects()
        if (readings.isNotEmpty()) {
            item {
                SectionTitle("Blood-pressure readings")
                Card {
                    readings.forEachIndexed { i, m ->
                        if (i > 0) HorizontalDivider(color = Palette.Line)
                        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("${Fmt.int(m.num("value"))}/${Fmt.int(m.num("value2"))} mmHg", modifier = Modifier.weight(1f))
                            Text(Fmt.ago(m.optLong("unix")), style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
                            TextButton(onClick = { scope.launch { Actions.deleteMeasure(m.optLong("id")) } }) { Text("Delete", color = Palette.TextDim) }
                        }
                    }
                }
            }
        }
        item {
            Note("Health Radar isn't a medical device. If something feels wrong, trust that over any number here and talk to a doctor.")
            Spacer(Modifier.height(24.dp))
        }
    }
    if (addBp) {
        BloodPressureDialog(onDismiss = { addBp = false }) { sys, dia ->
            addBp = false
            scope.launch { Actions.addMeasure("bp", sys, dia, "mmHg") }
        }
    }
}

/** Nightly values as bars; the dashed lines mark 5 and 15 an hour. */
@Composable
fun NightBars(values: List<Double>, height: Dp = 70.dp) {
    Canvas(Modifier.fillMaxWidth().height(height)) {
        if (values.isEmpty()) return@Canvas
        val top = maxOf(20.0, values.maxOrNull() ?: 0.0)
        val w = size.width / values.size
        fun y(v: Double) = (size.height - (v / top) * size.height).toFloat()
        for (line in listOf(5.0, 15.0)) {
            drawLine(Palette.Line, Offset(0f, y(line)), Offset(size.width, y(line)), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 6f)))
        }
        values.forEachIndexed { i, v ->
            val c = when {
                v >= 15 -> Palette.Bad
                v >= 5 -> Palette.Warn
                else -> Palette.Sleep
            }
            val h = (v / top * size.height).toFloat().coerceAtLeast(2f)
            drawRect(c, Offset(i * w + w * 0.15f, size.height - h), Size(w * 0.7f, h))
        }
    }
}

@Composable
fun BloodPressureDialog(onDismiss: () -> Unit, onSave: (Double, Double) -> Unit) {
    var sys by remember { mutableStateOf("") }
    var dia by remember { mutableStateOf("") }
    val s = sys.toDoubleOrNull()?.takeIf { it in 60.0..260.0 }
    val d = dia.toDoubleOrNull()?.takeIf { it in 30.0..160.0 }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Blood pressure") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(sys, { sys = it.filter(Char::isDigit).take(3) }, label = { Text("Systolic (top)") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                OutlinedTextField(dia, { dia = it.filter(Char::isDigit).take(3) }, label = { Text("Diastolic (bottom)") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                Note("From a cuff. Saved with the current time.")
            }
        },
        confirmButton = { TextButton(onClick = { if (s != null && d != null) onSave(s, d) }, enabled = s != null && d != null) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** Health tab card: cardiovascular age. */
@Composable
fun CardioAgeCard(nav: Nav, view: AppView) {
    val c = view.j.obj("cardio_age") ?: return
    SectionTitle("Cardiovascular age", action = "Details") { nav.push(Screen.CardioAge) }
    Card(onClick = { nav.push(Screen.CardioAge) }) {
        if (c.bool("experimental")) ExperimentalTag(Modifier.padding(bottom = 6.dp))
        if (c.bool("available")) {
            Row(verticalAlignment = Alignment.Bottom) {
                Text(cardioAgeText(c), style = MaterialTheme.typography.headlineMedium, color = Palette.Heart)
                Text("  years", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
            }
            Note(cardioAgeCompare(c) ?: if (c.str("source") == "oura") "Oura's latest estimate from your history." else "From the shape of your pulse overnight.")
        } else {
            Text(
                when {
                    c.str("source") == "oura" -> "Not shared yet"
                    c.bool("waiting_for_oura") -> "Waiting for an Oura value"
                    else -> "Building"
                },
                style = MaterialTheme.typography.titleMedium,
            )
            Note(cardioAgeWaiting(c))
        }
    }
}

private fun cardioAgeWaiting(c: JSONObject?): String = when {
    c.str("source") == "oura" -> "Oura hasn't shared a cardiovascular age for your account yet. It appears here after the next sync once Oura has one."
    c.bool("waiting_for_oura") -> "The app has pulse readings but no Oura value to line them up with, and on its own the number would be too rough to show. Sign in to your Oura account and sync once to bring in your Oura history."
    c.bool("recording") -> "Needs 3 nights of pulse-shape readings."
    else -> "Turn on Pulse shape in the ring's measurement settings."
}

private fun cardioAgeCompare(c: JSONObject?): String? {
    val real = c.num("chronological")?.takeIf { it > 0 } ?: return null
    val lo = c.num("low")
    val hi = c.num("high")
    if (lo != null && hi != null) {
        return when {
            hi < real -> "Younger than your age (${real.roundToInt()})"
            lo > real -> "Older than your age (${real.roundToInt()})"
            else -> "Around your age (${real.roundToInt()})"
        }
    }
    val age = c.num("age") ?: return null
    val d = (age - real).roundToInt()
    return when {
        d <= -2 -> "${-d} years younger than your age"
        d >= 2 -> "$d years older than your age"
        else -> "In line with your age"
    }
}

@Composable
fun CardioAgeScreen(nav: Nav, view: AppView?) {
    val c = view?.j?.obj("cardio_age")
    DetailScaffold("Cardiovascular age", onBack = { nav.pop() }) {
        item {
            if (c.bool("experimental")) ExperimentalTag(Modifier.padding(top = 10.dp))
            if (c.bool("available")) {
                Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.padding(vertical = 10.dp)) {
                    Text(cardioAgeText(c), style = MaterialTheme.typography.headlineLarge, color = Palette.Heart)
                    Text("  years", color = Palette.TextDim, modifier = Modifier.padding(bottom = 6.dp))
                }
                cardioAgeCompare(c)?.let { Text(it, style = MaterialTheme.typography.titleMedium) }
                if (c.num("low") != null) Note("A range, not a single number: the method links pulse shape to age across many people, so any one reading carries a wide margin.")
            } else {
                Text(if (c.bool("waiting_for_oura")) "Waiting for an Oura value" else "Building", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(vertical = 10.dp))
                Note(cardioAgeWaiting(c))
            }
            Note("How old your arteries behave, judged from how your pulse wave is shaped. Stiffer arteries send the pulse's reflection back sooner, which changes its shape.")
        }
        val series = view?.trend("vascular_age")?.takeLast(90) ?: emptyList()
        if (series.size >= 2) {
            item {
                SectionTitle("Over time")
                Card {
                    LineChart(series.mapIndexed { i, p -> i.toDouble() to p.second }, Palette.Heart, height = 90.dp, dots = true)
                    Note("${Fmt.shortDate(series.first().first)} – ${Fmt.shortDate(series.last().first)}")
                }
            }
        }
        item {
            SectionTitle("How it's worked out")
            Card {
                when {
                    c.str("source") == "oura" -> Note("This is Oura's estimate from your account. Once the ring is paired with this app and Pulse shape is on, the app makes its own.")
                    else -> {
                        Note("With Pulse shape on, the ring records a few 10-second pulse waveforms each night. The app finds the five waves of each beat's second derivative and turns their aging index into years, using the published relation from Takazawa et al. (Hypertension, 1998).")
                        Note("It's lined up with your Oura history's cardiovascular age, then follows how your pulse shape changes. Whether those changes track real changes in your arteries hasn't been checked, so it's marked experimental.")
                        c.obj("oura_latest")?.let { o -> KeyValue("Oura's last value", "${Fmt.int(o.num("age"))} years") }
                        c.num("nights")?.let { KeyValue("Nights in the last two weeks", Fmt.int(it)) }
                    }
                }
            }
            Note("Not a medical test. Regular aerobic exercise, not smoking, and keeping blood pressure, cholesterol and blood sugar in range are what keep arteries young.")
            Spacer(Modifier.height(24.dp))
        }
    }
}
