@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.OuraCloud
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.num
import io.github.bags156.oura.ring.RingManager
import kotlinx.coroutines.launch
import org.json.JSONObject

/** ‹ Today › with sync status. */
@Composable
fun DayHeader(nav: Nav, view: AppView?, showSync: Boolean = true) {
    val day = nav.day(view)
    val activity by RingManager.activity.collectAsState()
    val context = LocalContext.current
    val gate = rememberBluetoothGate()
    Row(Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = { nav.older(view) }, enabled = view != null) {
            Icon(AppIcons.Back, "Previous day", tint = Palette.TextDim)
        }
        Text(
            nav.loadingDate?.let { Fmt.dayTitle(it) } ?: day?.let { Fmt.dayTitle(it.ymd) } ?: "Today",
            style = MaterialTheme.typography.headlineSmall,
            modifier = Modifier.weight(1f).clickable { nav.push(Screen.Calendar) },
        )
        IconButton(onClick = { nav.newer(view) }, enabled = nav.canGoNewer()) {
            Icon(AppIcons.Forward, "Next day", tint = Palette.TextDim)
        }
        IconButton(onClick = { nav.push(Screen.Calendar) }) {
            Icon(AppIcons.Calendar, "Calendar", tint = Palette.TextDim)
        }
        if (showSync) {
            val cloud by OuraCloud.state.collectAsState()
            val busy = if (Repository.prefs.cloud) cloud.busy else activity.busy
            IconButton(
                onClick = { if (Repository.prefs.cloud) Actions.syncNow(context) else gate { Actions.syncNow(context) } },
                enabled = !busy,
            ) {
                Icon(AppIcons.Refresh, "Sync", tint = if (busy) Palette.TextFaint else Palette.Text)
            }
        }
    }
    SyncStatusLine()
    ArchiveNote(nav)
}

/** Where an older day's data comes from, and the way back to today. */
@Composable
fun ArchiveNote(nav: Nav) {
    val a = nav.archive
    val loading = nav.loadingDate
    if (a == null && loading == null) return
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 4.dp)) {
        Text(
            when {
                loading != null -> "Loading…"
                a?.empty == true -> "No data for this date."
                a?.source == "oura" && Repository.prefs.cloud -> "Oura's scores and stages for this day."
                a?.source == "oura" -> "From your imported Oura history — Oura's own scores and stages."
                else -> "Scored as of this day."
            },
            style = MaterialTheme.typography.bodySmall,
            color = Palette.TextDim,
            modifier = Modifier.weight(1f),
        )
        Pill("Today", Palette.Readiness) { nav.today() }
    }
}

/** The small "‹ Fri, Nov 27 ›" switcher used inside detail screens. */
@Composable
fun DayPager(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    Row(Modifier.fillMaxWidth().padding(bottom = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.Center) {
        IconButton(onClick = { nav.older(view) }, enabled = view != null) {
            Icon(AppIcons.Back, "Previous day", tint = Palette.TextDim)
        }
        Text(
            nav.loadingDate?.let { Fmt.dayTitle(it) } ?: day?.let { Fmt.dayTitle(it.ymd) } ?: "—",
            style = MaterialTheme.typography.titleMedium,
            color = Palette.TextDim,
            modifier = Modifier.clickable { nav.push(Screen.Calendar) },
        )
        IconButton(onClick = { nav.newer(view) }, enabled = nav.canGoNewer()) {
            Icon(AppIcons.Forward, "Next day", tint = Palette.TextDim)
        }
    }
}

@Composable
fun SyncStatusLine() {
    val activity by RingManager.activity.collectAsState()
    val prefs = Repository.prefs
    if (prefs.cloud) {
        CloudSyncStatusLine()
        return
    }
    if (activity.busy) {
        Column(Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
            val detail = buildString {
                append(activity.phase)
                if (activity.detail.isNotEmpty()) append(" · ").append(activity.detail)
                if (activity.eventsSynced > 0) append(" · ${activity.eventsSynced} events")
            }
            Text(detail, style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
            LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 4.dp), color = Palette.Readiness, trackColor = Palette.Line)
        }
    } else if (!prefs.demoMode && Repository.vault.hasKey()) {
        val err = prefs.lastSyncError
        Text(
            if (err != null) "Last sync failed: $err" else "Synced ${Fmt.ago(prefs.lastSyncUnix)}",
            style = MaterialTheme.typography.bodySmall,
            color = if (err != null) Palette.Warn else Palette.TextFaint,
            modifier = Modifier.padding(bottom = 6.dp),
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TodayScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    val scope = rememberCoroutineScope()
    var tagDialog by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf<JSONObject?>(null) }
    val context = LocalContext.current
    val prefs = Repository.prefs

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { DayHeader(nav, view) }
        item {
            if (prefs.cloud) {
                if (prefs.demoMode) Banner("You're exploring demo data.", Palette.Sleep, "Connect Oura") { nav.push(Screen.OuraAccount) }
                if (!prefs.demoMode && !OuraCloud.signedIn()) Banner("Not connected to your Oura account.", Palette.Warn, "Sign in") { nav.push(Screen.OuraAccount) }
            } else {
                if (prefs.demoMode) Banner("You're exploring demo data.", Palette.Sleep, "Pair ring") { nav.push(Screen.Pair) }
                if (!prefs.demoMode && !Repository.vault.hasKey()) Banner("No ring paired yet.", Palette.Warn, "Pair") { nav.push(Screen.Pair) }
            }
            if (view?.restActive == true) {
                Banner("Rest mode is on — activity goals are paused.", Palette.Readiness, "Turn off") { scope.launch { Actions.setRestMode(false) } }
            }
            view?.clockWarnings?.firstOrNull()?.let { Banner(it, Palette.Warn) }
        }
        if (view == null) {
            item { Note("Loading…") }
            return@LazyColumn
        }
        if (!view.hasData || day == null) {
            item {
                Card {
                    Text("No ring data yet", style = MaterialTheme.typography.titleMedium)
                    Note("Wear your ring overnight, then sync. Sleep, readiness and activity appear after the first night.")
                    if (!prefs.demoMode && Repository.vault.hasKey()) {
                        Button(onClick = { Actions.syncNow(context) }) { Text("Sync now") }
                    }
                }
            }
            return@LazyColumn
        }

        item {
            Spacer(Modifier.height(8.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                val r = day.readiness
                Column(Modifier.clickable { nav.push(Screen.Readiness) }) {
                    ScoreRing(r?.score, Palette.Readiness, "READINESS", sublabel = if (r?.restMode == true) "Rest mode" else r?.label)
                }
                val s = day.sleep
                Column(Modifier.clickable { nav.tab = Tab.Sleep }) {
                    ScoreRing(s?.score?.score, Palette.Sleep, "SLEEP", sublabel = s?.score?.label ?: if (s != null) Fmt.dur(s.totalMin) else null)
                }
                val a = day.activity
                Column(Modifier.clickable { nav.tab = Tab.Activity }) {
                    ScoreRing(a?.score?.score, Palette.Activity, "ACTIVITY", sublabel = if (a?.partial == true) "so far" else a?.score?.label)
                }
            }
        }
        if (nav.dayIndex == 0) {
            item {
                view.digest?.takeIf { it.isNotBlank() }?.let {
                    Text(it, style = MaterialTheme.typography.bodyLarge, color = Palette.TextDim, modifier = Modifier.padding(top = 14.dp))
                }
            }
        }

        // detected activities waiting for a decision (today and yesterday)
        val since = java.time.LocalDate.now().minusDays(1).atStartOfDay(java.time.ZoneId.systemDefault()).toEpochSecond().toDouble()
        val pending = if (nav.dayIndex <= 1) view.detected.filter { (it.num("start_unix") ?: 0.0) >= since }.takeLast(3).reversed() else emptyList()
        if (pending.isNotEmpty()) {
            item {
                SectionTitle("Activity detected")
                Card {
                    pending.forEachIndexed { i, a ->
                        if (i > 0) androidx.compose.material3.HorizontalDivider(color = Palette.Line, modifier = Modifier.padding(vertical = 6.dp))
                        val guess = a.optString("kind").takeIf { it.isNotBlank() && it != "other" }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f).clickable { confirm = a }) {
                                Text(
                                    "${guess?.let { a.optString("kind_label") } ?: a.optString("intensity").replaceFirstChar { it.uppercase() }} · ${Fmt.dur(a.num("duration_min"))}",
                                    style = MaterialTheme.typography.titleSmall,
                                )
                                Text(
                                    listOfNotNull(
                                        Fmt.clock(a.num("start_unix")),
                                        "about ${Fmt.int(a.num("kcal"))} cal",
                                        a.num("avg_hr")?.let { "${Fmt.int(it)} bpm" },
                                    ).joinToString(" · ") + if (guess != null) "\nTap to change the type" else "",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = Palette.TextDim,
                                )
                            }
                            TextButton(onClick = {
                                if (guess != null) scope.launch { Actions.confirmDetected(a, guess) } else confirm = a
                            }) { Text("Add", color = Palette.Activity) }
                            TextButton(onClick = { scope.launch { Actions.dismissDetected(a.optString("key")) } }) { Text("Dismiss", color = Palette.TextDim) }
                        }
                    }
                }
            }
        }

        // body battery
        item { BodyBatteryCard(nav, day, view) }
        if (day.isToday && battery(day) != null) item {
            Spacer(Modifier.height(10.dp))
            EnergyCheckIn(view)
        }

        // heart rate
        item {
            SectionTitle("Heart rate", action = "Details") { nav.push(Screen.Heart) }
            Card(onClick = { nav.push(Screen.Heart) }) {
                val latest = view.latestHr
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (nav.dayIndex == 0 && nav.archive == null) Fmt.int(latest.num("latest")) else Fmt.int(day.sleep?.lowestHr),
                        style = MaterialTheme.typography.headlineMedium,
                        color = Palette.Heart,
                    )
                    Text(
                        if (nav.dayIndex == 0 && nav.archive == null) " bpm · " + latestCaption(latest, day.ymd) else " bpm lowest overnight",
                        color = Palette.TextDim,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.weight(1f),
                    )
                    if (!Repository.prefs.cloud) OutlinedButton(onClick = { nav.push(Screen.Live) }) { Text("Live") }
                }
                if (day.heartHours.isNotEmpty()) HourBars(day.heartHours, Modifier.padding(top = 10.dp), height = 80.dp)
            }
        }

        // stress
        day.stress?.let { st ->
            item {
                SectionTitle("Stress", action = "Details") { nav.push(Screen.Stress) }
                Card(onClick = { nav.push(Screen.Stress) }) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(st.summary, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        Text("${Fmt.dur(st.stressed)} stressed · ${Fmt.dur(st.restored)} restored", style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
                    }
                    if (st.timeline.any { it != null }) {
                        StressStrip(st.timeline, Modifier.padding(top = 10.dp))
                        Spacer(Modifier.height(8.dp))
                        StressLegend()
                    }
                }
            }
        }

        // activity progress
        day.activity?.let { a ->
            item {
                SectionTitle("Activity goal", action = "Details") { nav.tab = Tab.Activity }
                Card(onClick = { nav.tab = Tab.Activity }) {
                    val pct = ((a.activeKcal ?: 0.0) / (a.goalKcal ?: 450.0)).toFloat().coerceIn(0f, 1f)
                    Row(verticalAlignment = Alignment.Bottom) {
                        Text("${Fmt.int(a.activeKcal)}", style = MaterialTheme.typography.headlineMedium, color = Palette.Activity)
                        Text(" / ${Fmt.int(a.goalKcal)} active cal", color = Palette.TextDim, modifier = Modifier.weight(1f).padding(bottom = 4.dp))
                        Text("${Fmt.steps(a.steps)} steps", color = Palette.TextDim, modifier = Modifier.padding(bottom = 4.dp))
                    }
                    LinearProgressIndicator(
                        progress = { pct },
                        modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        color = Palette.Activity,
                        trackColor = Palette.Line,
                    )
                }
            }
        }

        // vitals from last night
        day.sleep?.let { s ->
            item {
                SectionTitle("Last night")
                StatRow(
                    Triple("RESTING HR", Fmt.int(s.lowestHr, " bpm"), null),
                    Triple("HRV", Fmt.int(s.hrv, " ms"), null),
                    Triple("TEMP", Fmt.tempDelta(s.tempDev), null),
                )
                Spacer(Modifier.height(8.dp))
                StatRow(
                    Triple("SPO₂", Fmt.int(s.spo2, "%"), null),
                    Triple("BREATHING", Fmt.one(s.breath, "/min"), null),
                    Triple("TOTAL SLEEP", Fmt.dur(s.totalWithNapsMin ?: s.totalMin), null),
                )
            }
        }

        // workouts
        item {
            SectionTitle("Workouts")
            for (w in day.workouts) {
                Card(Modifier.padding(bottom = 8.dp), onClick = { nav.push(Screen.WorkoutDetail(w.id)) }) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(w.kind.replaceFirstChar { it.uppercase() }, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        Text("${Fmt.dur(w.durationMin)} · ${Fmt.int(w.kcal)} cal", color = Palette.TextDim, style = MaterialTheme.typography.bodySmall)
                    }
                    Note("${Fmt.clock(w.startUnix)}${w.avgHr?.let { " · avg ${it.toInt()} bpm" } ?: ""}")
                }
            }
            if (nav.dayIndex == 0) {
                Button(
                    onClick = { nav.push(Screen.Workout) },
                    colors = ButtonDefaults.buttonColors(containerColor = Palette.Activity, contentColor = Palette.Bg),
                ) {
                    Icon(AppIcons.Play, null)
                    Spacer(Modifier.width(6.dp))
                    Text(if (Repository.prefs.cloud) "Log a workout" else "Start a workout")
                }
            } else if (day.workouts.isEmpty()) {
                Note("No workouts this day.")
            }
        }

        // tags
        item {
            SectionTitle("Tags", action = "Add") { tagDialog = true }
            if (day.tags.isEmpty()) Note("Tag things that might affect your body — caffeine, alcohol, a late meal, travel…")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (t in day.tags) {
                    Pill("${t.optString("tag")} · ${Fmt.clock(t.num("unix"))}", Palette.Text) {
                        scope.launch { Actions.deleteRow("tags", t.optLong("id")) }
                    }
                }
            }
            if (day.tags.isNotEmpty()) Note("Tap a tag to remove it.")
            Spacer(Modifier.height(24.dp))
        }
    }

    if (tagDialog) {
        TagDialog(day, onDismiss = { tagDialog = false }) { tag, note ->
            tagDialog = false
            scope.launch { Actions.addTag(tag, note) }
        }
    }
    confirm?.let { a ->
        WorkoutKindDialog(
            title = "What was it?",
            onDismiss = { confirm = null },
            suggested = a.optString("kind").takeIf { it.isNotBlank() && it != "other" },
        ) { kind ->
            confirm = null
            scope.launch { Actions.confirmDetected(a, kind) }
        }
    }
}

val TAG_PRESETS = listOf(
    "Caffeine", "Alcohol", "Late meal", "Big meal", "Stress", "Sick", "Travel", "Meditation",
    "Sauna", "Cold plunge", "Nap", "Medication", "Screen time", "Hydration", "Supplements", "Party",
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TagDialog(day: DayView?, onDismiss: () -> Unit, onSave: (String, String) -> Unit) {
    var tag by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add a tag") },
        text = {
            Column {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (p in TAG_PRESETS) Pill(p, if (tag == p) Palette.Readiness else Palette.TextDim) { tag = p }
                }
                OutlinedTextField(tag, { tag = it }, label = { Text("Tag") }, singleLine = true, modifier = Modifier.padding(top = 10.dp))
                OutlinedTextField(note, { note = it }, label = { Text("Note (optional)") }, modifier = Modifier.padding(top = 6.dp))
            }
        },
        confirmButton = { TextButton(onClick = { if (tag.isNotBlank()) onSave(tag.trim(), note) }, enabled = tag.isNotBlank()) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

val WORKOUT_KINDS = listOf(
    "Walking", "Running", "Cycling", "Strength training", "HIIT", "Yoga", "Hiking", "Swimming",
    "Rowing", "Elliptical", "Dancing", "Golf", "Tennis", "Basketball", "Pickleball", "Other",
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun WorkoutKindDialog(title: String, onDismiss: () -> Unit, suggested: String? = null, onPick: (String) -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                if (suggested != null) {
                    Text("Looks like ${suggested.lowercase()} from your movement and heart rate.", style = MaterialTheme.typography.bodySmall, color = Palette.TextDim, modifier = Modifier.padding(bottom = 8.dp))
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val kinds = WORKOUT_KINDS.sortedByDescending { it.lowercase() == suggested }
                    for (k in kinds) Pill(k, if (k.lowercase() == suggested) Palette.Activity else Palette.Text) { onPick(k.lowercase()) }
                }
            }
        },
        confirmButton = {},
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
fun ScoreHeadline(score: Int?, label: String?, color: androidx.compose.ui.graphics.Color, caption: String) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 8.dp)) {
        ScoreRing(score, color, caption, size = 120.dp)
        Spacer(Modifier.width(18.dp))
        Column {
            Text(label ?: "Not enough data", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Normal)
        }
    }
}

/** "latest at 16:45", or "last reading yesterday at 16:45" when it isn't from today. */
private fun latestCaption(latest: org.json.JSONObject?, today: String): String {
    val hm = latest?.optString("hm")?.takeIf { it.isNotBlank() } ?: return "latest"
    val date = latest.optString("date")
    if (date.isBlank() || date == today) return "latest at $hm"
    val yesterday = runCatching { java.time.LocalDate.parse(today).minusDays(1).toString() }.getOrNull()
    return if (date == yesterday) "last reading yesterday at $hm" else "last reading $date at $hm"
}
