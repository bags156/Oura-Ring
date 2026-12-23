@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package io.github.bags156.oura.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.obj
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.str
import java.time.LocalDate
import java.util.Locale
import kotlinx.coroutines.launch
import org.json.JSONObject

private fun epochDayTitle(d: Int?): String =
    d?.let { Fmt.dayTitle(LocalDate.ofEpochDay(it.toLong()).toString()) } ?: "—"

private fun pts(v: Double?): String = if (v == null) "—" else "±" + String.format(Locale.US, "%.1f", v)

private fun pct(v: Double?): String = if (v == null) "—" else String.format(Locale.US, "%.1f%%", v)

/**
 * Import your Oura data export and see how closely this app reproduces Oura's
 * scoring on your own history, before and after calibration.
 */
@Composable
fun CalibrationScreen(nav: Nav, view: AppView?) {
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf(Repository.historyStatus()) }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var confirmClear by remember { mutableStateOf(false) }
    var vo2Dialog by remember { mutableStateOf(false) }
    val demo = Repository.prefs.demoMode
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        busy = true
        message = null
        scope.launch {
            val r = Repository.importOuraExport(uri)
            busy = false
            r.onSuccess { j ->
                val days = j.obj("import").int("days") ?: 0
                message = "Imported $days days of Oura history." +
                    if (demo) " It went into your ring data — turn off demo mode to see it." else ""
                status = Repository.historyStatus()
            }.onFailure { message = it.message ?: "Import failed" }
        }
    }
    val pick = { picker.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream", "text/csv", "text/comma-separated-values", "text/plain")) }
    val cal = status.obj("calibration")
    val imp = status.obj("import")
    val available = cal.bool("available")

    DetailScaffold("Oura history", onBack = { nav.pop() }) {
        item {
            Note(
                "Import the data export from your Oura account. The app learns how Oura scored you — each " +
                    "contributor's curve, the weights, your activity goal, your step count, your stress and resilience " +
                    "levels — and applies it to the ring's data. Baselines are mature from the first night, and " +
                    "trends reach back past the switch.",
                Modifier.padding(vertical = 8.dp),
            )
        }
        if (busy) {
            item {
                Card {
                    Text("Reading and calibrating…", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(8.dp))
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
        }
        message?.let { m -> item { Banner(m, if (m.startsWith("Imported")) Palette.Good else Palette.Warn) } }
        if (!available) {
            item {
                SectionTitle("Get your export")
                Card {
                    Text("Before you factory-reset the ring", style = MaterialTheme.typography.titleSmall)
                    Note("1. Sign in to the Oura Membership Hub (membership.ouraring.com) → My account → Export data. It's free, even without a membership.")
                    Note("2. Oura emails a ZIP when it's ready — this can take a few days.")
                    Note("3. Import that ZIP here. The older trends CSV from Oura on the Web works too.")
                    Spacer(Modifier.height(8.dp))
                    Button(onClick = pick, enabled = !busy) { Text("Import Oura export") }
                }
            }
        } else {
            item {
                val fromAccount = imp.str("source") == "account"
                SectionTitle(if (demo) "Imported history (demo)" else if (fromAccount) "Learned from your Oura account" else "Imported history")
                Card {
                    Text("${cal.int("days") ?: 0} days", style = MaterialTheme.typography.headlineSmall)
                    Note("${epochDayTitle(cal.int("first_day"))} – ${epochDayTitle(cal.int("last_day"))}")
                    if (fromAccount) Note("Updates after every sync with your Oura account, so it keeps learning while you use the Oura app.")
                    imp?.let { i ->
                        KeyValue("Nights", Fmt.int(i.num("nights")))
                        KeyValue("Days with Oura scores", Fmt.int(i.num("readiness_scores")))
                        i.int("workouts_added")?.takeIf { it > 0 }?.let { KeyValue("Workouts added", "$it") }
                    }
                    Spacer(Modifier.height(8.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = pick, enabled = !busy) { Text("Import again") }
                        OutlinedButton(onClick = { confirmClear = true }, enabled = !busy) { Text("Remove") }
                    }
                }
            }
            item {
                SectionTitle("Accuracy on your own history")
                Card {
                    Note("Your Oura days' raw metrics run through this app's scoring and are compared with the scores Oura gave you. Each day is predicted by curves fitted without it.")
                    val e2e = cal.obj("end_to_end")
                    for ((key, label) in listOf("sleep" to "Sleep score", "readiness" to "Readiness", "activity" to "Activity score")) {
                        val e = e2e.obj(key) ?: continue
                        KeyValue(label, "${pts(e.num("mae"))} pts · was ${pts(e.num("default_mae"))}", valueColor = Palette.Good)
                        Note("Within 5 points on ${Fmt.int(e.num("within5")?.times(100))}% of ${Fmt.int(e.num("n"))} days (built-in: ${Fmt.int(e.num("default_within5")?.times(100))}%)")
                    }
                    cal.obj("steps")?.let { s ->
                        KeyValue("Daily steps", "${pct(s.num("mape"))} · was ${pct(s.num("default_mape"))}", valueColor = if (s.bool("used")) Palette.Good else Palette.Text)
                        Note("Median error vs. Oura's step count — a model of your own steps per minute of movement.")
                    }
                    cal.obj("kcal")?.let { k ->
                        KeyValue("Active calories", "${pct(k.num("mape"))} · was ${pct(k.num("default_mape"))}", valueColor = if (k.bool("used")) Palette.Good else Palette.Text)
                    }
                    cal.obj("resilience")?.num("accuracy")?.let {
                        KeyValue("Resilience level", "${Fmt.int(it * 100)}% of days match")
                    }
                    cal.obj("goal")?.let { g ->
                        KeyValue("Activity goal", "${Fmt.int(g.num("base"))} cal at readiness 75 · ${String.format(Locale.US, "%+.1f", g.num("slope") ?: 0.0)}/pt")
                    }
                    cal.obj("stress")?.let { s ->
                        KeyValue("Typical day (stress)", "${Fmt.dur(s.num("stressed_min"))} stressed · ${Fmt.dur(s.num("restored_min"))} restored")
                    }
                }
            }
            item {
                // after the switch to direct ring mode: how this app's own readings are lined up
                val appView by Repository.view.collectAsState()
                val br = appView?.calibration.obj("bridge")
                if (br != null && !Repository.prefs.cloud && (br.int("oura_nights") ?: 0) >= 7) {
                    val n = br.int("nights") ?: 0
                    val of = br.int("of") ?: 14
                    SectionTitle("Lining up with Oura")
                    Card {
                        Text(
                            when {
                                n < 3 -> "Starts after 3 nights with the ring ($n so far)"
                                n < of -> "$n of $of nights"
                                else -> "Settled after $of nights"
                            },
                            style = MaterialTheme.typography.titleSmall,
                        )
                        br.num("lowest_hr")?.let { s ->
                            KeyValue("Resting heart rate", if (kotlin.math.abs(s) < 0.3) "matches Oura" else "reads ${Fmt.one(kotlin.math.abs(s))} bpm ${if (s > 0) "higher" else "lower"}")
                        }
                        br.num("hrv_ratio")?.let { r ->
                            val pct = ((r - 1.0) * 100).toInt()
                            KeyValue("HRV", if (kotlin.math.abs(pct) < 2) "matches Oura" else "reads ${kotlin.math.abs(pct)}% ${if (pct > 0) "higher" else "lower"}")
                        }
                        br.num("breath")?.let { s ->
                            KeyValue("Breathing rate", if (kotlin.math.abs(s) < 0.2) "matches Oura" else "reads ${Fmt.one(kotlin.math.abs(s))}/min ${if (s > 0) "higher" else "lower"}")
                        }
                        Note(
                            "This app measures heart rate and HRV its own way. For its first two weeks it compares its nights " +
                                "with your last Oura nights and moves its readings onto Oura's scale, so your baselines don't " +
                                "mistake a new method for a change in you. Then it stops adjusting, so real changes still show.",
                        )
                    }
                }
            }
            item {
                val st = status.obj("staging")
                var pref by remember { mutableStateOf(Repository.setting("staging_source") ?: "auto") }
                SectionTitle("Sleep stages")
                Card {
                    if (st.bool("available")) {
                        KeyValue("Agreement with Oura's stages", "${Fmt.int(st.num("accuracy")?.times(100))}% of 30-s epochs", valueColor = Palette.Good)
                        Note(
                            "Your personal staging model, measured on ${st.int("nights_test")} recent nights it never saw " +
                                "(trained on ${st.int("nights_train")}). Cohen's κ ${String.format(Locale.US, "%.2f", st.num("kappa") ?: 0.0)}; " +
                                "guessing from the time of night alone scores ${Fmt.int(st.num("baseline_accuracy")?.times(100))}%.",
                        )
                        KeyValue("Deep sleep per night", "±${Fmt.int(st.num("deep_mae"))} min")
                        KeyValue("REM per night", "±${Fmt.int(st.num("rem_mae"))} min")
                        KeyValue("Light sleep per night", "±${Fmt.int(st.num("light_mae"))} min")
                        KeyValue("Awake per night", "±${Fmt.int(st.num("awake_mae"))} min")
                        Note("It learned Oura's own 30-second stages for your nights from the ring's 5-minute heart rate and HRV and 30-second movement — what the ring keeps measuring after the switch — following the design of Oura's published staging study.")
                        Spacer(Modifier.height(6.dp))
                        Text("Stages shown in the app", style = MaterialTheme.typography.titleSmall)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for ((key, label) in listOf("auto" to "Automatic", "personal" to "Personal model", "ring" to "Ring's own")) {
                                FilterChip(
                                    selected = pref == key,
                                    onClick = {
                                        pref = key
                                        scope.launch { Repository.setSetting("staging_source", key) }
                                    },
                                    label = { Text(label) },
                                )
                            }
                        }
                        Note(
                            when {
                                pref == "ring" -> "Using the ring's on-board staging."
                                pref == "personal" -> "Using your personal model."
                                status.bool("staging_used") -> "Automatic: using your personal model (it clears 60% agreement and κ 0.4)."
                                else -> "Automatic: using the ring's on-board staging — the model didn't clear 60% agreement and κ 0.4."
                            },
                        )
                    } else {
                        Note("A personal staging model needs nights with Oura's hypnogram in the export (sleepmodel.csv). This import didn't include enough of them.")
                        if (cal.obj("staging") != null) {
                            Note("Meanwhile, deep and REM minutes are mapped onto your Oura distribution once the ring has three weeks of nights.")
                        }
                    }
                }
            }
            item {
                SectionTitle("Contributors")
                Card {
                    for (c in cal.arr("contributors").objects()) {
                        val used = c.bool("used")
                        KeyValue(
                            "${scoreName(c.str("score"))} · ${c.str("label") ?: ""}",
                            if (used) "your curve ${pts(c.num("mae"))}" else "built-in ${pts(c.num("default_mae"))}",
                            valueColor = if (used) Palette.Good else Palette.TextDim,
                        )
                    }
                    Note("Your curve is used only where it beats the built-in one on your history.")
                }
            }
            item {
                Note(
                    "This measures how faithfully the app reproduces Oura's scoring from the same inputs. The ring's own " +
                        "measurements can still differ from what Oura's app would have computed — most of all sleep " +
                        "stages, which Oura re-scores on your phone with its own model.",
                    Modifier.padding(vertical = 8.dp),
                )
            }
        }
        item {
            SectionTitle("VO₂ max")
            Card {
                val f = view?.fitness
                Row {
                    Column(Modifier.weight(1f)) {
                        Text("${Fmt.one(f.num("vo2max"))} ml/kg/min", style = MaterialTheme.typography.titleMedium)
                        Note(vo2MethodText(f))
                    }
                }
                Spacer(Modifier.height(6.dp))
                OutlinedButton(onClick = { vo2Dialog = true }) { Text("Enter a lab or device VO₂ max") }
            }
        }
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("Remove imported history?") },
            text = { Text("Scores go back to the built-in curves and baselines rebuild from the ring's own nights. Your ring data is not touched.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmClear = false
                    scope.launch {
                        Repository.clearHistory()
                        status = Repository.historyStatus()
                        message = null
                    }
                }) { Text("Remove") }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("Cancel") } },
        )
    }
    if (vo2Dialog) {
        var text by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { vo2Dialog = false },
            title = { Text("VO₂ max") },
            text = {
                Column {
                    Text("From a lab test or another device. The app keeps it current as your resting heart rate changes.")
                    OutlinedTextField(text, { text = it.filter { c -> c.isDigit() || c == '.' } }, label = { Text("ml/kg/min") }, singleLine = true, modifier = Modifier.padding(top = 8.dp))
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    val v = text.toDoubleOrNull()?.takeIf { it in 10.0..90.0 } ?: return@TextButton
                    vo2Dialog = false
                    scope.launch { Repository.setManualVo2(v) }
                }) { Text("Save") }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = { vo2Dialog = false; scope.launch { Repository.setManualVo2(null) } }) { Text("Clear") }
                    TextButton(onClick = { vo2Dialog = false }) { Text("Cancel") }
                }
            },
        )
    }
}

private fun scoreName(s: String?): String = when (s) {
    "sleep" -> "Sleep"
    "readiness" -> "Readiness"
    "activity" -> "Activity"
    else -> s ?: ""
}

fun vo2MethodText(f: JSONObject?): String {
    val anchor = f.obj("anchor")
    return when (f.str("method")) {
        "anchored" -> {
            val src = if (anchor.bool("manual")) "the value you entered" else "your last Oura VO₂ max"
            "Anchored to $src (${Fmt.one(anchor.num("vo2"))} on ${anchor.str("ymd")?.let { Fmt.dayTitle(it) } ?: "—"}) and carried forward with your resting heart rate."
        }
        "oura" -> "Oura's estimate from ${anchor.str("ymd")?.let { Fmt.dayTitle(it) } ?: "—"}. Oura updates it after walks it can use for a fitness test."
        "none" -> "Oura hasn't estimated your VO₂ max yet — it needs a few outdoor walks with the ring."
        "heart_rate_ratio" -> "Estimated from your resting heart rate and age-predicted max heart rate, averaged with a profile-based estimate. Import your Oura history or enter a tested value to anchor it."
        else -> "Estimated from your profile until the ring has a week of nights."
    }
}
