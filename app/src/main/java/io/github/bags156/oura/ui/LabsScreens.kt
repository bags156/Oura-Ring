@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.health.connect.client.PermissionController
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.obj
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.str
import io.github.bags156.oura.health.Glucose
import io.github.bags156.oura.health.HealthConnectExporter
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlinx.coroutines.launch
import org.json.JSONObject

fun labColor(status: String?): Color = when (status) {
    "high", "low" -> Palette.Warn
    else -> Palette.Text
}

private fun labStatusText(status: String?): String = when (status) {
    "high" -> "Above range"
    "low" -> "Below range"
    else -> "In range"
}

private fun dateOf(unix: Long): String =
    Instant.ofEpochSecond(unix).atZone(ZoneId.systemDefault()).toLocalDate().format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))

private fun fmtLab(v: Double?): String = when {
    v == null -> "—"
    v >= 100 || v == Math.floor(v) -> Fmt.int(v)
    v >= 10 -> Fmt.one(v)
    else -> String.format(java.util.Locale.getDefault(), "%.2f", v).trimEnd('0').trimEnd('.', ',')
}

/** Health tab cards for labs and glucose. */
@Composable
fun LabsAndGlucoseCards(nav: Nav, view: AppView) {
    val labs = view.j.obj("labs")
    val markers = labs.arr("markers").objects()
    SectionTitle("Lab results", action = "Open") { nav.push(Screen.Labs) }
    Card(onClick = { nav.push(Screen.Labs) }) {
        if (markers.isEmpty()) {
            Text("Add your blood work", style = MaterialTheme.typography.titleMedium)
            Note("Keep cholesterol, HbA1c, vitamin D and more in one place and watch them change over time.")
        } else {
            val flagged = labs.num("flagged")?.toInt() ?: 0
            Text(
                if (flagged == 0) "${markers.size} results, all in range" else "${markers.size} results, $flagged outside the typical range",
                style = MaterialTheme.typography.titleMedium,
                color = if (flagged == 0) Palette.Good else Palette.Warn,
            )
            for (m in markers.sortedByDescending { it.optLong("unix") }.take(3)) {
                KeyValue(m.optString("label"), "${fmtLab(m.num("latest"))} ${m.optString("unit")}", valueColor = labColor(m.str("status")))
            }
        }
    }
    val g = view.j.obj("glucose")
    SectionTitle("Glucose", action = "Open") { nav.push(Screen.Glucose) }
    Card(onClick = { nav.push(Screen.Glucose) }) {
        if (!g.bool("available")) {
            Text("Connect a glucose monitor", style = MaterialTheme.typography.titleMedium)
            Note("Readings from your monitor's app through Health Connect, next to your sleep, activity and meals.")
        } else {
            Row(verticalAlignment = Alignment.Bottom) {
                Text(Fmt.int(g.obj("latest").num("value")), style = MaterialTheme.typography.headlineMedium, color = glucoseColor(g.obj("latest").num("value")))
                Text("  mg/dL · ${Fmt.ago(g.obj("latest")?.optDouble("unix")?.toLong() ?: 0L)}", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
            }
            Note("Average ${Fmt.int(g.num("mean"))} mg/dL · ${Fmt.int(g.num("tir"))}% in range over ${g.num("days")?.toInt() ?: 0} days")
        }
    }
}

fun glucoseColor(v: Double?): Color = when {
    v == null -> Palette.TextDim
    v < 70 -> Palette.Bad
    v > 180 -> Palette.Warn
    else -> Palette.Good
}

@Composable
fun LabsScreen(nav: Nav, view: AppView?) {
    val labs = view?.j?.obj("labs")
    val markers = labs.arr("markers").objects()
    val catalog = labs.arr("catalog").objects()
    val scope = rememberCoroutineScope()
    var adding by remember { mutableStateOf(false) }
    DetailScaffold("Lab results", onBack = { nav.pop() }, actions = { TextButton(onClick = { adding = true }) { Text("Add", color = Palette.Readiness) } }) {
        item {
            Note(
                "Ranges are typical adult reference ranges" +
                    (if (labs.bool("sex_known")) ", for your sex where they differ. " else ". Set your sex in your profile for the right HDL, hemoglobin, ferritin and creatinine ranges. ") +
                    "Your lab prints its own range on the report, and that's the one to go by.",
            )
        }
        if (markers.isEmpty()) {
            item {
                Card {
                    Text("No results yet", style = MaterialTheme.typography.titleMedium)
                    Note("Add values from your latest blood test. Each one keeps its history so you can see the trend.")
                    Spacer(Modifier.height(8.dp))
                    OutlinedButton(onClick = { adding = true }) { Text("Add a result") }
                }
            }
        }
        for ((group, items) in markers.groupBy { it.optString("group") }) {
            item {
                SectionTitle(group)
                Card {
                    items.forEachIndexed { i, m ->
                        if (i > 0) HorizontalDivider(color = Palette.Line)
                        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(m.optString("label"), modifier = Modifier.weight(1f))
                                Text("${fmtLab(m.num("latest"))} ${m.optString("unit")}", color = labColor(m.str("status")))
                            }
                            val change = m.num("change")
                            Note(
                                listOfNotNull(
                                    labStatusText(m.str("status")),
                                    m.optString("range").takeIf { it.isNotBlank() }?.let { "typical $it" },
                                    change?.let { (if (it > 0) "+" else "") + fmtLab(it) + " since last" },
                                    dateOf(m.optLong("unix")),
                                ).joinToString(" · "),
                            )
                            val hist = m.arr("history").objects()
                            if (hist.size >= 2) {
                                LineChart(hist.mapIndexed { k, h -> k.toDouble() to (h.num("value") ?: 0.0) }, labColor(m.str("status")).takeIf { it != Palette.Text } ?: Palette.Readiness, height = 44.dp, dots = true)
                            }
                            TextButton(onClick = { nav.push(Screen.LabMarker(m.optString("key"))) }) { Text("History", color = Palette.TextDim) }
                        }
                    }
                }
            }
        }
        item { Spacer(Modifier.height(24.dp)) }
    }
    if (adding) {
        AddLabDialog(catalog, onDismiss = { adding = false }) { key, unit, value, unix ->
            adding = false
            scope.launch { Actions.addMeasure("lab:$key", value, null, unit, unix) }
        }
    }
}

@Composable
fun LabMarkerScreen(nav: Nav, view: AppView?, key: String) {
    val m = view?.j?.obj("labs").arr("markers").objects().firstOrNull { it.optString("key") == key }
    val scope = rememberCoroutineScope()
    DetailScaffold(m?.optString("label") ?: "Lab result", onBack = { nav.pop() }) {
        if (m == null) {
            item { Note("No results for this marker.") }
            return@DetailScaffold
        }
        item {
            Text("${fmtLab(m.num("latest"))} ${m.optString("unit")}", style = MaterialTheme.typography.headlineMedium, color = labColor(m.str("status")), modifier = Modifier.padding(vertical = 10.dp))
            Note("${labStatusText(m.str("status"))} · typical ${m.optString("range")}")
        }
        item {
            SectionTitle("History")
            Card {
                m.arr("history").objects().reversed().forEachIndexed { i, h ->
                    if (i > 0) HorizontalDivider(color = Palette.Line)
                    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(dateOf(h.optLong("unix")), modifier = Modifier.weight(1f))
                        Text("${fmtLab(h.num("value"))} ${h.optString("unit").ifBlank { m.optString("unit") }}", color = labColor(h.str("status")))
                        TextButton(onClick = { scope.launch { Actions.deleteMeasure(h.optLong("id")) } }) { Text("Delete", color = Palette.TextDim) }
                    }
                }
            }
        }
    }
}

@Composable
fun AddLabDialog(catalog: List<JSONObject>, onDismiss: () -> Unit, onSave: (String, String, Double, Long) -> Unit) {
    var key by remember { mutableStateOf<String?>(null) }
    var unit by remember { mutableStateOf<String?>(null) }
    var value by remember { mutableStateOf("") }
    var date by remember { mutableStateOf(LocalDate.now().toString()) }
    val marker = catalog.firstOrNull { it.optString("key") == key }
    val units = marker?.optJSONArray("units")?.let { a -> (0 until a.length()).mapNotNull { a.optJSONObject(it) } } ?: emptyList()
    val chosen = units.firstOrNull { it.optString("unit") == unit } ?: units.firstOrNull()
    val chosenUnit = chosen?.optString("unit") ?: marker?.optString("unit") ?: ""
    val v = value.replace(',', '.').toDoubleOrNull()?.takeIf { it >= 0 }
    val day = runCatching { LocalDate.parse(date.trim()) }.getOrNull()?.takeIf { !it.isAfter(LocalDate.now()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(marker?.optString("label") ?: "Add a lab result") },
        text = {
            Column(Modifier.heightIn(max = 460.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (marker == null) {
                    for ((group, items) in catalog.groupBy { it.optString("group") }) {
                        Text(group, style = MaterialTheme.typography.labelMedium, color = Palette.TextDim)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (c in items) Pill(c.optString("label"), Palette.Text) { key = c.optString("key"); unit = null }
                        }
                    }
                } else {
                    if (units.size > 1) {
                        Text("Unit on your report", style = MaterialTheme.typography.labelMedium, color = Palette.TextDim)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (u in units) {
                                val name = u.optString("unit")
                                Pill(name, if (name == chosenUnit) Palette.Readiness else Palette.TextDim) { unit = name }
                            }
                        }
                    }
                    OutlinedTextField(
                        value, { value = it.filter { c -> c.isDigit() || c == '.' || c == ',' }.take(8) },
                        label = { Text("Value ($chosenUnit)") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    )
                    OutlinedTextField(date, { date = it.take(10) }, label = { Text("Test date (YYYY-MM-DD)") }, singleLine = true, isError = day == null)
                    Note(
                        "Typical range: ${chosen?.optString("range") ?: marker.optString("range")}." +
                            if (units.size > 1) " These units don't convert exactly, so pick the one on your report." else " Use the unit shown; convert if your report uses another.",
                    )
                    TextButton(onClick = { key = null }) { Text("Pick another marker", color = Palette.TextDim) }
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = marker != null && v != null && day != null,
                onClick = {
                    if (marker != null && v != null && day != null) {
                        onSave(marker.optString("key"), chosenUnit, v, day.atTime(12, 0).atZone(ZoneId.systemDefault()).toEpochSecond())
                    }
                },
            ) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
fun GlucoseScreen(nav: Nav, view: AppView?) {
    val g = view?.j?.obj("glucose")
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = Repository.prefs
    var connected by remember { mutableStateOf(prefs.glucose) }
    var adding by remember { mutableStateOf(false) }
    val hcAvailable = remember { HealthConnectExporter.available(context) }
    val launcher = rememberLauncherForActivityResult(PermissionController.createRequestPermissionResultContract()) { granted ->
        if (Glucose.permission in granted) {
            prefs.glucose = true
            connected = true
            scope.launch {
                Repository.syncGlucose(force = true)
                Repository.refresh()
            }
        } else {
            Actions.toast(context, "Health Connect didn't allow reading glucose")
        }
    }
    DetailScaffold("Glucose", onBack = { nav.pop() }, actions = { TextButton(onClick = { adding = true }) { Text("Add", color = Palette.Readiness) } }) {
        item {
            Card {
                if (connected) {
                    Text("Reading from Health Connect", style = MaterialTheme.typography.titleSmall)
                    Note("New readings from your monitor's app arrive every 15 minutes while this app refreshes.")
                    TextButton(onClick = { prefs.glucose = false; connected = false }) { Text("Stop reading glucose", color = Palette.TextDim) }
                } else {
                    Text("Connect a glucose monitor", style = MaterialTheme.typography.titleSmall)
                    Note("Turn on Health Connect sharing in your monitor's app (Dexcom, Libre, Stelo, Lingo and others), then allow this app to read glucose. You can also add finger-stick readings by hand.")
                    Spacer(Modifier.height(6.dp))
                    OutlinedButton(onClick = { launcher.launch(setOf(Glucose.permission)) }, enabled = hcAvailable) { Text(if (hcAvailable) "Connect" else "Health Connect isn't available") }
                }
            }
        }
        if (!g.bool("available")) {
            item { Note("No readings in the last 14 days.") }
            return@DetailScaffold
        }
        item {
            val latest = g.obj("latest")
            Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.padding(top = 12.dp)) {
                Text(Fmt.int(latest.num("value")), style = MaterialTheme.typography.headlineLarge, color = glucoseColor(latest.num("value")))
                Text("  mg/dL · ${Fmt.ago(latest?.optDouble("unix")?.toLong() ?: 0L)}", color = Palette.TextDim, modifier = Modifier.padding(bottom = 6.dp))
            }
            Spacer(Modifier.height(10.dp))
            StatRow(
                Triple("Average", "${Fmt.int(g.num("mean"))} mg/dL", "${g.num("days")?.toInt() ?: 0} days"),
                Triple("In range", "${Fmt.int(g.num("tir"))}%", "70–180 mg/dL"),
                Triple("GMI", g.num("gmi")?.let { Fmt.one(it, "%") } ?: "—", "estimated A1c"),
            )
        }
        val today = g.arr("today")
        if (today != null && today.length() >= 2) {
            item {
                SectionTitle("Today")
                Card {
                    GlucoseCurve((0 until today.length()).mapNotNull { i -> today.optJSONArray(i)?.let { it.optDouble(0) to it.optDouble(1) } })
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        for (l in listOf("12a", "6a", "12p", "6p", "12a")) Text(l, style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
                    }
                    Note("Shaded band: 70–180 mg/dL.")
                }
            }
        }
        item {
            SectionTitle("Last 14 days")
            Card {
                KeyValue("Time in range (70–180)", "${Fmt.int(g.num("tir"))}%", valueColor = Palette.Good)
                KeyValue("Time above 180", "${Fmt.int(g.num("above"))}%", valueColor = if ((g.num("above") ?: 0.0) > 25) Palette.Warn else Palette.Text)
                KeyValue("Time below 70", "${Fmt.int(g.num("below"))}%", valueColor = if ((g.num("below") ?: 0.0) > 4) Palette.Bad else Palette.Text)
                g.num("cv")?.let { KeyValue("Variability (CV)", "${Fmt.int(it)}%", valueColor = if (it > 36) Palette.Warn else Palette.Text) }
                for (d in g.arr("daily").objects().takeLast(14).reversed()) {
                    val ymd = LocalDate.ofEpochDay(d.optLong("day")).toString()
                    KeyValue(Fmt.shortDate(ymd), "avg ${Fmt.int(d.num("mean"))} · ${Fmt.int(d.num("tir"))}% in range")
                }
                Note(if (g.bool("continuous")) "Targets from the international consensus on glucose monitoring: over 70% in range, under 4% below 70, variability 36% or less." else "With a handful of readings a day these are rough; a monitor gives the full picture.")
            }
        }
        val meals = g.arr("meals").objects()
        item {
            SectionTitle("After meals")
            Card {
                if (meals.isEmpty()) {
                    Note("Add a tag with \"meal\" in it (Big meal, Late meal, or your own like \"Lunch meal\") when you eat, and the rise afterwards shows up here.")
                } else {
                    meals.reversed().forEachIndexed { i, m ->
                        if (i > 0) HorizontalDivider(color = Palette.Line)
                        Column(Modifier.padding(vertical = 6.dp)) {
                            Row {
                                Text("${m.optString("label")} · ${Fmt.clock(m.num("unix"))}", modifier = Modifier.weight(1f))
                                Text("+${Fmt.int(m.num("rise"))} mg/dL", color = if ((m.num("rise") ?: 0.0) >= 50) Palette.Warn else Palette.Text)
                            }
                            Note(
                                "Peak ${Fmt.int(m.num("peak"))} after ${Fmt.dur(m.num("peak_min"))}" +
                                    (m.num("back_min")?.let { " · back to baseline in ${Fmt.dur(it)}" } ?: " · still above baseline 2 hours later"),
                            )
                        }
                    }
                }
            }
            Note("Glucose here is for your own understanding, not for diabetes treatment decisions.")
            Spacer(Modifier.height(24.dp))
        }
    }
    if (adding) {
        GlucoseDialog(onDismiss = { adding = false }) { v ->
            adding = false
            scope.launch { Actions.addMeasure("glucose", v, null, "mg/dL") }
        }
    }
}

/** Today's glucose as 15-minute means over a 70–180 band. Points: (minute of day, mg/dL). */
@Composable
fun GlucoseCurve(points: List<Pair<Double, Double>>) {
    Canvas(Modifier.fillMaxWidth().height(140.dp)) {
        val lo = 40.0
        val hi = maxOf(220.0, (points.maxOfOrNull { it.second } ?: 0.0) + 10)
        fun x(m: Double) = (m / 1440.0 * size.width).toFloat()
        fun y(v: Double) = (size.height - (v - lo) / (hi - lo) * size.height).toFloat()
        drawRect(Palette.Good.copy(alpha = 0.08f), Offset(0f, y(180.0)), androidx.compose.ui.geometry.Size(size.width, y(70.0) - y(180.0)))
        for (line in listOf(70.0, 180.0)) {
            drawLine(Palette.Line, Offset(0f, y(line)), Offset(size.width, y(line)), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6f, 6f)))
        }
        val path = Path()
        var prev: Double? = null
        for ((m, v) in points) {
            if (prev == null || m - prev > 45) path.moveTo(x(m), y(v)) else path.lineTo(x(m), y(v))
            prev = m
        }
        drawPath(path, Palette.Readiness, style = Stroke(width = 2.5.dp.toPx()))
    }
}

@Composable
fun GlucoseDialog(onDismiss: () -> Unit, onSave: (Double) -> Unit) {
    var text by remember { mutableStateOf("") }
    val v = text.toDoubleOrNull()?.takeIf { it in 20.0..600.0 }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Glucose reading") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(text, { text = it.filter(Char::isDigit).take(3) }, label = { Text("mg/dL") }, singleLine = true, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number))
                Note("Saved with the current time.")
            }
        },
        confirmButton = { TextButton(onClick = { if (v != null) onSave(v) }, enabled = v != null) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
