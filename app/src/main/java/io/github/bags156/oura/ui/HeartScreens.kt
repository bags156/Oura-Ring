@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.num
import io.github.bags156.oura.ring.RingManager
import io.github.bags156.oura.ring.RingService
import io.github.bags156.oura.ring.WorkoutTracker
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun HeartScreen(nav: Nav, view: AppView?) {
    val day = nav.day(view)
    DetailScaffold("Heart rate", onBack = { nav.pop() }) {
        item { DayPager(nav, view) }
        item {
            val hours = day?.heartHours.orEmpty()
            Card {
                Text("Through the day", style = MaterialTheme.typography.titleSmall)
                if (hours.isEmpty()) Note("No heart-rate readings for this day yet.")
                else HourBars(hours, Modifier.padding(top = 10.dp), height = 150.dp)
                val meds = hours.mapNotNull { it.num("median") }
                if (meds.isNotEmpty()) {
                    Note("Range ${Fmt.int(hours.mapNotNull { it.num("low") }.minOrNull())}–${Fmt.int(hours.mapNotNull { it.num("high") }.maxOrNull())} bpm · daytime median ${Fmt.int(meds.sorted()[meds.size / 2])} bpm")
                }
            }
        }
        if (!Repository.prefs.cloud) {
            item {
                Spacer(Modifier.height(10.dp))
                Button(onClick = { nav.push(Screen.Live) }, colors = ButtonDefaults.buttonColors(containerColor = Palette.Heart, contentColor = Palette.Bg)) {
                    Text("Measure live heart rate")
                }
            }
        } else {
            item { Note("Heart rate in 5-minute steps, as your ring reported it to Oura.") }
        }
        day?.sleep?.let { s ->
            item {
                SectionTitle("Overnight")
                StatRow(
                    Triple("LOWEST", Fmt.int(s.lowestHr, " bpm"), null),
                    Triple("AVERAGE", Fmt.int(s.avgHr, " bpm"), null),
                    Triple("HRV", Fmt.int(s.hrv, " ms"), null),
                )
                if (s.hr.size > 2) Card(Modifier.padding(top = 8.dp)) { LineChart(s.hr, Palette.Heart, baseline = s.lowestHr) }
            }
        }
        item {
            SectionTitle("Resting heart rate trend", action = "See all") { nav.push(Screen.Trends("rhr")) }
            Card { TrendChart(view?.trend("rhr")?.takeLast(30).orEmpty(), Palette.Heart, height = 110.dp) }
        }
        item {
            Note("Hourly bars show the 5th–95th percentile of the ring's readings with the median marked. With daytime heart rate on, the ring measures every few minutes while you're still.")
        }
    }
}

@Composable
fun LiveScreen(nav: Nav) {
    val live by RingManager.live.collectAsState()
    val activity by RingManager.activity.collectAsState()
    val context = LocalContext.current
    val gate = rememberBluetoothGate()
    LaunchedEffect(Unit) {
        if (Repository.prefs.demoMode || !Repository.vault.hasKey() || WorkoutTracker.state.value.active) return@LaunchedEffect
        if (!live.running) gate { RingService.start(context, RingService.ACTION_LIVE) }
    }
    DisposableEffect(Unit) {
        onDispose { if (!WorkoutTracker.state.value.active) RingManager.stopLive() }
    }
    DetailScaffold("Live heart rate", onBack = { nav.pop() }) {
        item {
            Column(Modifier.fillMaxWidth().padding(vertical = 30.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(live.bpm?.toString() ?: "—", fontSize = 96.sp, fontWeight = FontWeight.Light, color = Palette.Heart)
                Text("bpm", color = Palette.TextDim)
                Spacer(Modifier.height(8.dp))
                Text(
                    when {
                        Repository.prefs.demoMode -> "Live heart rate needs your paired ring (demo mode is on)."
                        live.error != null -> "Stopped: ${live.error}"
                        live.running && live.bpm == null -> activity.detail.ifBlank { "Connecting…" }
                        live.running -> "Live from your ring"
                        else -> "Not running"
                    },
                    color = Palette.TextDim,
                    textAlign = TextAlign.Center,
                )
            }
        }
        item {
            val pts = live.samples.takeLast(300).map { (it.first / 1000.0) to it.second.toDouble() }
            if (pts.size > 2) Card { LineChart(pts, Palette.Heart, height = 140.dp) }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.padding(top = 16.dp)) {
                if (live.running) {
                    OutlinedButton(onClick = { RingManager.stopLive() }) { Text("Stop") }
                } else if (!Repository.prefs.demoMode && Repository.vault.hasKey()) {
                    Button(onClick = { gate { RingService.start(context, RingService.ACTION_LIVE) } }) { Text("Start") }
                }
            }
            Note("Keep the ring snug and your hand still. Live mode uses more battery, so it stops after 10 minutes.")
        }
    }
}

@Composable
fun WorkoutScreen(nav: Nav) {
    val st by WorkoutTracker.state.collectAsState()
    val context = LocalContext.current
    val gate = rememberBluetoothGate()
    val scope = rememberCoroutineScope()
    var pickKind by remember { mutableStateOf(false) }
    var manual by remember { mutableStateOf(false) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(st.active) {
        while (st.active) {
            now = System.currentTimeMillis()
            delay(1000)
        }
    }
    DetailScaffold("Workout", onBack = { nav.pop() }) {
        if (!st.active) {
            item {
                Spacer(Modifier.height(12.dp))
                if (st.message.isNotBlank()) Banner(st.message, Palette.Readiness)
                if (Repository.prefs.cloud) {
                    Text("Workouts come from the Oura app.", style = MaterialTheme.typography.bodyLarge)
                    Note("Start a workout in the Oura app (or let it detect one) and it shows up here after the next sync. You can also log one here; it stays on this phone.")
                    OutlinedButton(onClick = { manual = true }, modifier = Modifier.padding(top = 8.dp)) { Text("Log a past workout") }
                } else {
                Text("Track a workout with live heart rate from your ring.", style = MaterialTheme.typography.bodyLarge)
                Note("Heart rate, duration and calories are recorded on your phone. Keep the phone within Bluetooth range (about 10 m).")
                Spacer(Modifier.height(10.dp))
                val canTrack = !Repository.prefs.demoMode && Repository.vault.hasKey()
                Button(
                    onClick = { gate { pickKind = true } },
                    enabled = canTrack,
                    colors = ButtonDefaults.buttonColors(containerColor = Palette.Activity, contentColor = Palette.Bg),
                ) { Text("Start tracking") }
                if (!canTrack) Note("Pair your ring to track workouts live.")
                OutlinedButton(onClick = { manual = true }, modifier = Modifier.padding(top = 8.dp)) { Text("Log a past workout") }
                }
            }
        } else {
            item {
                val elapsed = (now - st.startMs) / 1000
                Column(Modifier.fillMaxWidth().padding(vertical = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(st.kind.replaceFirstChar { it.uppercase() }, style = MaterialTheme.typography.titleLarge)
                    Text(
                        String.format(java.util.Locale.US, "%d:%02d:%02d", elapsed / 3600, (elapsed / 60) % 60, elapsed % 60),
                        fontSize = 56.sp,
                        fontWeight = FontWeight.Light,
                    )
                    val bpm = st.samples.lastOrNull()?.second
                    Text("${bpm ?: "—"} bpm", fontSize = 36.sp, color = Palette.Heart)
                    if (st.message.isNotBlank()) Text(st.message, color = Palette.TextDim, textAlign = TextAlign.Center)
                    val zone = bpm?.let { hrZone(it) }
                    if (zone != null) Pill(zone.first, zone.second)
                }
            }
            item {
                val pts = st.samples.takeLast(600).map { it.first.toDouble() to it.second.toDouble() }
                if (pts.size > 2) Card { LineChart(pts, Palette.Heart, height = 140.dp) }
                val avg = st.samples.map { it.second }.average().takeUnless { it.isNaN() }
                if (avg != null) Note("Average ${avg.toInt()} bpm · max ${st.samples.maxOf { it.second }} bpm")
            }
            item {
                Button(
                    onClick = { WorkoutTracker.stop() },
                    colors = ButtonDefaults.buttonColors(containerColor = Palette.Bad, contentColor = Palette.Bg),
                    modifier = Modifier.padding(top = 12.dp),
                ) { Text("Finish & save") }
            }
        }
    }
    if (pickKind) {
        WorkoutKindDialog("Choose an activity", onDismiss = { pickKind = false }) { kind ->
            pickKind = false
            WorkoutTracker.start(context, kind)
        }
    }
    if (manual) {
        ManualWorkoutDialog(onDismiss = { manual = false }) { kind, minutesAgo, minutes, kcal ->
            manual = false
            scope.launch {
                Actions.saveManualWorkout(kind, System.currentTimeMillis() / 1000 - minutesAgo * 60L, minutes, kcal)
                Actions.toast(context, "Workout saved")
            }
        }
    }
}

/** Zone by % of age-predicted max HR (220 − age). */
fun hrZone(bpm: Int): Pair<String, androidx.compose.ui.graphics.Color> {
    val age = runCatching { Repository.profile().age }.getOrDefault(35.0)
    val pct = bpm / (220 - age)
    return when {
        pct >= 0.9 -> "Zone 5 · max" to Palette.Bad
        pct >= 0.8 -> "Zone 4 · hard" to Palette.Activity
        pct >= 0.7 -> "Zone 3 · moderate" to Palette.Warn
        pct >= 0.6 -> "Zone 2 · light" to Palette.Good
        else -> "Zone 1 · easy" to Palette.Relaxed
    }
}

@Composable
fun ManualWorkoutDialog(onDismiss: () -> Unit, onSave: (String, Int, Int, Double?) -> Unit) {
    var kind by remember { mutableStateOf("walking") }
    var minutes by remember { mutableStateOf("30") }
    var ago by remember { mutableStateOf("60") }
    var kcal by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Log a workout") },
        text = {
            Column {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (k in WORKOUT_KINDS.take(10)) Pill(k, if (kind == k.lowercase()) Palette.Activity else Palette.TextDim) { kind = k.lowercase() }
                }
                OutlinedTextField(minutes, { minutes = it.filter(Char::isDigit) }, label = { Text("Duration (minutes)") }, singleLine = true, modifier = Modifier.padding(top = 8.dp))
                OutlinedTextField(ago, { ago = it.filter(Char::isDigit) }, label = { Text("Started how many minutes ago") }, singleLine = true)
                OutlinedTextField(kcal, { kcal = it.filter { c -> c.isDigit() || c == '.' } }, label = { Text("Calories (optional)") }, singleLine = true)
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val m = minutes.toIntOrNull() ?: return@TextButton
                onSave(kind, ago.toIntOrNull() ?: m, m, kcal.toDoubleOrNull())
            }) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
fun WorkoutDetailScreen(nav: Nav, view: AppView?, id: Long) {
    val w = view?.days?.flatMap { it.workouts }?.firstOrNull { it.id == id }
    val scope = rememberCoroutineScope()
    var confirmDelete by remember { mutableStateOf(false) }
    DetailScaffold(w?.kind?.replaceFirstChar { it.uppercase() } ?: "Workout", onBack = { nav.pop() }) {
        if (w == null) {
            item { Note("This workout no longer exists.") }
            return@DetailScaffold
        }
        item {
            Text("${Fmt.clock(w.startUnix)} – ${Fmt.clock(w.endUnix)}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(vertical = 8.dp))
            StatRow(
                Triple("DURATION", Fmt.dur(w.durationMin), null),
                Triple("CALORIES", Fmt.int(w.kcal), null),
                Triple("AVG HR", Fmt.int(w.avgHr, " bpm"), w.maxHr?.let { "max ${it.toInt()}" }),
            )
        }
        if (w.hr.size > 2) item { Card(Modifier.padding(top = 10.dp)) { LineChart(w.hr, Palette.Heart, height = 160.dp) } }
        item {
            Note(
                when (w.source) {
                    "live" -> "Tracked live with your ring."
                    "detected" -> "Detected from the ring's movement and confirmed by you."
                    else -> "Logged manually."
                },
            )
            TextButton(onClick = { confirmDelete = true }) { Text("Delete workout", color = Palette.Bad) }
        }
    }
    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete this workout?") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    scope.launch { Actions.deleteRow("workouts", id) }
                    nav.pop()
                }) { Text("Delete", color = Palette.Bad) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Cancel") } },
        )
    }
}
