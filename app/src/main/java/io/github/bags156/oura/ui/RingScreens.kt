@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import androidx.health.connect.client.PermissionController
import io.github.bags156.oura.ble.FoundDevice
import io.github.bags156.oura.ble.RingScanner
import io.github.bags156.oura.core.backupDatabase
import io.github.bags156.oura.core.coreVersion
import io.github.bags156.oura.core.journalTagsJson
import io.github.bags156.oura.core.journalWorkoutsJson
import io.github.bags156.oura.core.researchExport
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.Profile
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.obj
import io.github.bags156.oura.data.points
import io.github.bags156.oura.health.HealthConnectExporter
import io.github.bags156.oura.health.PhoneSteps
import io.github.bags156.oura.ring.RingLog
import io.github.bags156.oura.ring.RingManager
import io.github.bags156.oura.ring.SyncScheduler
import java.io.File
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun RingScreen(nav: Nav, view: AppView?) {
    val status by RingManager.status.collectAsState()
    val activity by RingManager.activity.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val gate = rememberBluetoothGate()
    val prefs = Repository.prefs
    val paired = Repository.vault.hasKey()
    val device = view?.device

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { Text("Ring", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(vertical = 12.dp)) }
        item {
            Card {
                if (!paired) {
                    Text("No ring paired", style = MaterialTheme.typography.titleMedium)
                    Note("Pair a factory-reset Oura Ring 5 (or Gen 3 / Ring 4) with this app.")
                    Button(onClick = { nav.push(Screen.Pair) }) { Text("Pair a ring") }
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(prefs.ringName ?: "Oura Ring", style = MaterialTheme.typography.titleMedium)
                            Note("Serial ${prefs.ringSerial ?: "—"}")
                        }
                        val pct = status?.batteryPercent?.toInt() ?: device.num("battery_pct")?.toInt()
                        Column(horizontalAlignment = Alignment.End) {
                            Text(pct?.let { "$it%" } ?: "—", style = MaterialTheme.typography.headlineSmall, color = batteryColor(pct))
                            val charging = (status?.chargingProgress?.toInt() ?: 0) > 0
                            Text(if (charging) "charging" else "battery", style = MaterialTheme.typography.labelSmall, color = Palette.TextDim)
                        }
                    }
                    SyncStatusLine()
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { gate { Actions.syncNow(context) } }, enabled = !activity.busy) { Text("Sync now") }
                        OutlinedButton(onClick = { gate { scope.launch { RingManager.refreshStatus(context) } } }, enabled = !activity.busy) { Text("Check battery") }
                    }
                    if (!activity.busy && activity.detail.isNotBlank()) Note(activity.detail)
                }
            }
        }
        item {
            val hist = device?.arr("battery_history").points()
            if (hist.size > 2) {
                SectionTitle("Battery")
                Card {
                    LineChart(hist, Palette.Good, height = 90.dp, minY = 0.0, maxY = 100.0)
                    Note("Last 14 days")
                }
            }
        }
        if (paired && status != null) {
            item {
                SectionTitle("Ring details")
                Card {
                    KeyValue("Firmware", status?.firmware?.ifBlank { "—" } ?: "—")
                    KeyValue("Bluetooth address", status?.mac?.ifBlank { prefs.ringAddress ?: "—" } ?: "—")
                    KeyValue("Data on phone", "${Fmt.one(device.num("days_of_data"))} days · ${Fmt.steps(device.num("total_events"))} events")
                }
            }
        }
        // The way back to the Oura app: sign in to your Oura account instead of pairing the ring.
        item { SectionTitle("Data source") }
        item { MenuRow(AppIcons.Ring, "Oura account", "Use with the Oura app instead: sign in to read your Oura scores") { nav.push(Screen.OuraAccount) } }
        item { SectionTitle("Ring") }
        item { MenuRow(AppIcons.Search, "Find my ring", "Signal strength to the ring or its case") { nav.push(Screen.Locate) } }
        if (paired) item { MenuRow(AppIcons.Heart, "Measurements", "Daytime heart rate, SpO₂, steps, workout HR") { nav.push(Screen.Features) } }
        item { MenuRow(AppIcons.Refresh, "Background sync", if (prefs.backgroundSync) "Every ${prefs.syncIntervalMin} minutes" else "Off") { nav.push(Screen.BackgroundSync) } }
        item { SectionTitle("You") }
        item { MenuRow(AppIcons.Settings, "Profile", "Age, sex, height, weight · used for calories & VO₂ max") { nav.push(Screen.Profile) } }
        item { MenuRow(AppIcons.Activity, "Goals & units", "Activity target, steps, imperial/metric") { nav.push(Screen.Goals) } }
        item {
            val c = view?.calibration
            MenuRow(
                AppIcons.Check,
                "Oura history & calibration",
                if (c.bool("active")) "Calibrated to ${c.int("days")} days of your Oura scores" else "Import your Oura export to match its scoring to you",
            ) { nav.push(Screen.Calibration) }
        }
        item { MenuRow(AppIcons.Health, "Health Connect", if (prefs.healthConnect) "Exporting" else "Off") { nav.push(Screen.Data) } }
        item { SectionTitle("Data & security") }
        item { MenuRow(AppIcons.Tag, "Export & backup", "Database backup, research CSVs, journal") { nav.push(Screen.Data) } }
        if (paired) item { MenuRow(AppIcons.Ring, "Ring key", "Back up the key that pairs this phone with the ring") { nav.push(Screen.Key) } }
        item { MenuRow(AppIcons.Info, "Diagnostics", "Connection log") { nav.push(Screen.Diagnostics) } }
        item { MenuRow(AppIcons.Info, "About", "How this app works, what it can't do") { nav.push(Screen.About) } }
        item {
            SectionTitle("Demo")
            Card {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Demo data", style = MaterialTheme.typography.titleSmall)
                        Note("Explore the app with 45 days of generated data. Your real ring data is untouched.")
                    }
                    Switch(checked = prefs.demoMode, onCheckedChange = { on ->
                        scope.launch {
                            if (on) Repository.enterDemo() else Repository.leaveDemo()
                            nav.dayIndex = 0
                            SyncScheduler.ensureScheduled(context)
                        }
                    })
                }
            }
            Spacer(Modifier.height(32.dp))
        }
    }
}

fun batteryColor(pct: Int?) = when {
    pct == null -> Palette.TextDim
    pct <= 15 -> Palette.Bad
    pct <= 30 -> Palette.Warn
    else -> Palette.Good
}

@Composable
fun MenuRow(icon: ImageVector, title: String, subtitle: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, tint = Palette.TextDim)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(subtitle, style = MaterialTheme.typography.bodySmall, color = Palette.TextFaint)
        }
        Icon(AppIcons.Forward, null, tint = Palette.TextFaint)
    }
}

// ── measurements ─────────────────────────────────────────────────────────────

@Composable
fun FeaturesScreen(nav: Nav) {
    val features by RingManager.features.collectAsState()
    val activity by RingManager.activity.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val gate = rememberBluetoothGate()
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        if (features.isEmpty()) gate { scope.launch { RingManager.loadFeatures(context).onFailure { error = RingManager.readable(it) } } }
    }
    DetailScaffold("Measurements", onBack = { nav.pop() }) {
        item {
            Note("What the ring measures on its own. Changes are sent to the ring right away (it must be nearby).")
            if (activity.busy) LinearProgressIndicator(Modifier.fillMaxWidth(), color = Palette.Readiness, trackColor = Palette.Line)
            error?.let { Banner(it, Palette.Warn, "Retry") { scope.launch { RingManager.loadFeatures(context).onFailure { e -> error = RingManager.readable(e) }.onSuccess { error = null } } } }
        }
        items(features) { f ->
            Card(Modifier.padding(vertical = 4.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(f.name, style = MaterialTheme.typography.titleSmall)
                        Note(
                            when (f.mode.toInt()) {
                                0 -> "Off"
                                1 -> "On (automatic)"
                                2 -> "On request"
                                3 -> "Live"
                                else -> f.error ?: "Not available on this ring"
                            },
                        )
                    }
                    if (f.key != "resting_hr") {
                        Switch(
                            checked = f.mode.toInt() in 1..3,
                            enabled = !activity.busy && f.mode.toInt() != 255,
                            onCheckedChange = { on -> scope.launch { RingManager.setFeature(context, f.id, on).onFailure { error = RingManager.readable(it) } } },
                        )
                    }
                }
            }
        }
        item {
            Note("Daytime heart rate powers daytime stress and the heart-rate chart. Blood oxygen is measured overnight. Workout heart rate makes the ring sample faster while you exercise. Pulse shape records a few short pulse waveforms each night for cardiovascular age. All of these cost some battery.")
        }
    }
}

// ── find my ring ─────────────────────────────────────────────────────────────

@Composable
fun LocateScreen(nav: Nav) {
    val context = LocalContext.current
    val gate = rememberBluetoothGate()
    val seen = remember { mutableStateMapOf<String, FoundDevice>() }
    var scanning by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { gate { scanning = true } }
    if (scanning) {
        LaunchedEffect(scanning) {
            try {
                RingScanner.scan(context, includeCase = true).collect { f -> seen[f.address] = f }
            } catch (e: Exception) {
                error = e.message
                scanning = false
            }
        }
    }
    DisposableEffect(Unit) { onDispose { scanning = false } }
    DetailScaffold("Find my ring", onBack = { nav.pop() }) {
        item {
            Note("Walk around: the stronger the signal, the closer you are. A worn ring advertises every few seconds; a ring on its charger more often.")
            error?.let { Banner(it, Palette.Warn) }
            if (seen.isEmpty()) Note(if (scanning) "Searching…" else "Not scanning")
        }
        val now = System.currentTimeMillis()
        items(seen.values.sortedByDescending { it.rssi }) { f ->
            val mine = f.address.equals(Repository.prefs.ringAddress, ignoreCase = true)
            Card(Modifier.padding(vertical = 4.dp)) {
                Text(
                    (f.name ?: if (f.isChargingCase) "Charging case" else "Oura ring") + if (mine) " · yours" else "",
                    style = MaterialTheme.typography.titleSmall,
                )
                val strength = ((f.rssi + 100).coerceIn(0, 60) / 60f)
                LinearProgressIndicator(progress = { strength }, modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp), color = Palette.Readiness, trackColor = Palette.Line)
                Note("${proximity(f.rssi)} · ${f.rssi} dBm · seen ${((now - f.seenAtMs) / 1000).coerceAtLeast(0)} s ago")
            }
        }
    }
}

private fun proximity(rssi: Int) = when {
    rssi > -55 -> "Very close"
    rssi > -70 -> "Close"
    rssi > -85 -> "In the room"
    else -> "Far"
}

// ── profile, goals, units ────────────────────────────────────────────────────

@Composable
fun ProfileScreen(nav: Nav) {
    val scope = rememberCoroutineScope()
    val initial = remember { runCatching { Repository.profile() }.getOrDefault(Profile()) }
    var sex by remember { mutableStateOf(initial.sex) }
    var age by remember { mutableStateOf(initial.age.roundToInt().toString()) }
    val imperial = Repository.prefs.imperial
    var height by remember { mutableStateOf(if (imperial) (initial.heightM / 0.0254).roundToInt().toString() else (initial.heightM * 100).roundToInt().toString()) }
    var weight by remember { mutableStateOf(if (imperial) (initial.weightKg * 2.20462).roundToInt().toString() else initial.weightKg.roundToInt().toString()) }
    val context = LocalContext.current
    DetailScaffold("Profile", onBack = { nav.pop() }) {
        item {
            Note("Used for calories, VO₂ max and workout heart-rate zones. It stays on this phone.")
            Text("Sex", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(top = 10.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((k, l) in listOf("M" to "Male", "F" to "Female", "O" to "Other")) FilterChip(selected = sex == k, onClick = { sex = k }, label = { Text(l) })
            }
            OutlinedTextField(age, { age = it.filter(Char::isDigit) }, label = { Text("Age") }, singleLine = true, modifier = Modifier.fillMaxWidth().padding(top = 10.dp))
            OutlinedTextField(height, { height = it.filter(Char::isDigit) }, label = { Text(if (imperial) "Height (inches)" else "Height (cm)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(weight, { weight = it.filter { c -> c.isDigit() || c == '.' } }, label = { Text(if (imperial) "Weight (lb)" else "Weight (kg)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Button(onClick = {
                val h = height.toDoubleOrNull() ?: 0.0
                val w = weight.toDoubleOrNull() ?: 0.0
                val p = initial.copy(
                    sex = sex,
                    age = age.toDoubleOrNull()?.coerceIn(13.0, 110.0) ?: initial.age,
                    heightM = (if (imperial) h * 0.0254 else h / 100).takeIf { it in 1.0..2.5 } ?: initial.heightM,
                    weightKg = (if (imperial) w / 2.20462 else w).takeIf { it in 30.0..300.0 } ?: initial.weightKg,
                )
                scope.launch {
                    Repository.saveProfile(p)
                    Actions.toast(context, "Profile saved")
                    nav.pop()
                }
            }, modifier = Modifier.padding(top = 14.dp)) { Text("Save") }
        }
    }
}

@Composable
fun GoalsScreen(nav: Nav, view: AppView?) {
    val scope = rememberCoroutineScope()
    var kcal by remember { mutableStateOf(view?.goals.num("activity_kcal")?.roundToInt()?.toString() ?: "450") }
    var steps by remember { mutableStateOf(view?.goals.num("steps")?.roundToInt()?.toString() ?: "8000") }
    var imperial by remember { mutableStateOf(Repository.prefs.imperial) }
    val context = LocalContext.current
    DetailScaffold("Goals & units", onBack = { nav.pop() }) {
        item {
            OutlinedTextField(kcal, { kcal = it.filter(Char::isDigit) }, label = { Text("Daily active-calorie target") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Note("Your daily target moves up on high-readiness days and down when you need recovery.")
            OutlinedTextField(steps, { steps = it.filter(Char::isDigit) }, label = { Text("Daily step goal") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Text("Units", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(top = 14.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = imperial, onClick = { imperial = true }, label = { Text("°F · mi · lb") })
                FilterChip(selected = !imperial, onClick = { imperial = false }, label = { Text("°C · km · kg") })
            }
            Button(onClick = {
                Repository.prefs.units = if (imperial) "imperial" else "metric"
                scope.launch {
                    kcal.toIntOrNull()?.coerceIn(50, 3000)?.let { Repository.setSetting("activity_goal_kcal", it.toString()) }
                    steps.toIntOrNull()?.coerceIn(1000, 50000)?.let { Repository.setSetting("step_goal", it.toString()) }
                    Actions.toast(context, "Saved")
                    nav.pop()
                }
            }, modifier = Modifier.padding(top = 14.dp)) { Text("Save") }
        }
    }
}

@Composable
fun BackgroundSyncScreen(nav: Nav) {
    val context = LocalContext.current
    val prefs = Repository.prefs
    var on by remember { mutableStateOf(prefs.backgroundSync) }
    var interval by remember { mutableStateOf(prefs.syncIntervalMin) }
    var ignoring by remember { mutableStateOf(Actions.isIgnoringBatteryOptimizations(context)) }
    DetailScaffold("Background sync", onBack = { nav.pop() }) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 8.dp)) {
                Text("Sync automatically", modifier = Modifier.weight(1f))
                Switch(checked = on, onCheckedChange = {
                    on = it
                    prefs.backgroundSync = it
                    SyncScheduler.ensureScheduled(context)
                })
            }
            Text("How often", style = MaterialTheme.typography.labelLarge)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (m in listOf(30, 60, 120, 240)) {
                    FilterChip(selected = interval == m, onClick = {
                        interval = m
                        prefs.syncIntervalMin = m
                        SyncScheduler.ensureScheduled(context)
                    }, label = { Text(if (m < 60) "$m min" else "${m / 60} h") })
                }
            }
            Note(
                if (Repository.prefs.cloud) "Checks your Oura account for new data. The Oura app uploads from the ring when it syncs; opening this app also checks."
                else "The ring stores about a week of data, so syncing a few times a day is plenty. Opening the app also syncs.",
            )
        }
        item {
            SectionTitle("Reliability")
            Card {
                Text(if (ignoring) "Battery optimisation is off for this app" else "Android may delay background syncs", style = MaterialTheme.typography.titleSmall)
                Note("OnePlus and other phones aggressively pause background apps. Allowing this app to run unrestricted keeps syncs on schedule.")
                if (!ignoring) Button(onClick = { Actions.requestIgnoreBatteryOptimizations(context); ignoring = Actions.isIgnoringBatteryOptimizations(context) }) { Text("Allow background activity") }
            }
        }
    }
}

// ── export, Health Connect ───────────────────────────────────────────────────

private fun share(context: Context, file: File, mime: String) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    context.startActivity(
        Intent.createChooser(
            Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            "Share",
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}

@Composable
fun DataScreen(nav: Nav) {
    val view by Repository.view.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = Repository.prefs
    var hcOn by remember { mutableStateOf(prefs.healthConnect) }
    var busy by remember { mutableStateOf<String?>(null) }
    val hcAvailable = remember { HealthConnectExporter.available(context) }
    val hcLauncher = rememberLauncherForActivityResult(PermissionController.createRequestPermissionResultContract()) { granted ->
        if (granted.isNotEmpty()) {
            prefs.healthConnect = true
            hcOn = true
            scope.launch {
                busy = "Exporting to Health Connect…"
                val n = runCatching { HealthConnectExporter.export(context, days = 60) }.getOrElse { -1 }
                busy = null
                Actions.toast(context, if (n >= 0) "Exported $n records" else "Export failed")
            }
        } else {
            Actions.toast(context, "No Health Connect permissions granted")
        }
    }
    var phoneStepsOn by remember { mutableStateOf(prefs.phoneSteps) }
    val phoneStepsLauncher = rememberLauncherForActivityResult(PermissionController.createRequestPermissionResultContract()) { granted ->
        if (PhoneSteps.permission in granted) {
            prefs.phoneSteps = true
            phoneStepsOn = true
            scope.launch {
                busy = "Reading your phone's steps…"
                Repository.syncPhoneSteps(force = true)
                Repository.refresh()
                busy = null
            }
        } else {
            Actions.toast(context, "Step permission not granted")
        }
    }
    val exportsDir = File(context.cacheDir, "exports").apply { mkdirs() }

    DetailScaffold("Export & Health Connect", onBack = { nav.pop() }) {
        item {
            SectionTitle("Health Connect")
            Card {
                if (!hcAvailable) {
                    Note("Health Connect isn't available on this phone (it's built into Android 14+, or install it from the Play Store).")
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Write ring data to Health Connect", style = MaterialTheme.typography.titleSmall)
                            Note("Sleep & stages, heart rate, resting HR, HRV, SpO₂, breathing, steps, calories, distance, workouts, VO₂ max. Updated after every sync.")
                        }
                        Switch(checked = hcOn, onCheckedChange = { on ->
                            if (on) hcLauncher.launch(HealthConnectExporter.permissions)
                            else { prefs.healthConnect = false; hcOn = false }
                        })
                    }
                    if (prefs.lastHealthExportUnix > 0) Note("Last export ${Fmt.ago(prefs.lastHealthExportUnix)}")
                }
            }
        }
        if (hcAvailable) {
            item {
                SectionTitle("Step count")
                Card {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Calibrate steps with your phone", style = MaterialTheme.typography.titleSmall)
                            Note("Reads the steps your phone counts (Samsung Health, Google Fit or another app writing to Health Connect) and learns how the ring's movement maps to your real steps. Hours when the phone wasn't with you are ignored.")
                        }
                        Switch(checked = phoneStepsOn, onCheckedChange = { on ->
                            if (on) phoneStepsLauncher.launch(setOf(PhoneSteps.permission))
                            else { prefs.phoneSteps = false; phoneStepsOn = false; Repository.refreshAsync() }
                        })
                    }
                    val ps = view?.calibration?.obj("phone_steps")
                    when {
                        !phoneStepsOn -> {}
                        ps == null -> Note("Collecting: needs a week of days with the ring worn and phone steps recorded.")
                        ps.bool("used") -> Note("In use: daily steps ±${Fmt.one(ps.num("mape"))}% vs. your phone on held-out days (was ±${Fmt.one(ps.num("base_mape"))}%), from ${Fmt.int(ps.num("hours"))} hours over ${Fmt.int(ps.num("days"))} days.")
                        else -> Note("Not used yet: it doesn't beat the current estimate on held-out days (±${Fmt.one(ps.num("mape"))}% vs ±${Fmt.one(ps.num("base_mape"))}%).")
                    }
                }
            }
        }
        item {
            SectionTitle("Export")
            busy?.let { Banner(it, Palette.Readiness) }
            MenuRow(AppIcons.Tag, "Database backup", "One SQLite file with every ring record (no key)") {
                scope.launch {
                    busy = "Preparing backup…"
                    val f = File(exportsDir, "oura-ring-${System.currentTimeMillis() / 1000}.db")
                    val ok = withContext(Dispatchers.IO) { runCatching { backupDatabase(Repository.dbPath, f.path) }.isSuccess }
                    busy = null
                    if (ok) share(context, f, "application/octet-stream") else Actions.toast(context, "Backup failed")
                }
            }
            MenuRow(AppIcons.Health, "Research export (last 7 days)", "ZIP of raw beats, movement, SpO₂ and temperature CSVs") {
                scope.launch {
                    busy = "Building research export…"
                    val end = System.currentTimeMillis() / 1000.0
                    val path = withContext(Dispatchers.IO) {
                        runCatching {
                            researchExport(Repository.dbPath, end - 7 * 86400, end, listOf("rr_intervals", "rr_quality", "sleep_movement_30s", "motion_30s", "spo2_raw", "skin_temperature"), Repository.tzHours(), exportsDir.path)
                        }.getOrNull()
                    }
                    busy = null
                    if (path != null) share(context, File(path), "application/zip") else Actions.toast(context, "Export failed")
                }
            }
            MenuRow(AppIcons.Activity, "Journal (tags & workouts)", "JSON") {
                scope.launch {
                    val f = File(exportsDir, "journal.json")
                    withContext(Dispatchers.IO) {
                        f.writeText("{\"tags\":${journalTagsJson(Repository.journalPath)},\"workouts\":${journalWorkoutsJson(Repository.journalPath)}}")
                    }
                    share(context, f, "application/json")
                }
            }
            Note("Exports go through Android's share sheet — save them to Files, Drive, or send them to a computer. The database opens with open_oura's desktop tools (oura --db file.db dashboard).")
        }
    }
}

// ── ring key ─────────────────────────────────────────────────────────────────

@Composable
fun KeyScreen(nav: Nav) {
    val context = LocalContext.current
    var shown by remember { mutableStateOf(false) }
    var forget by remember { mutableStateOf(false) }
    var reset by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val gate = rememberBluetoothGate()
    DetailScaffold("Ring key", onBack = { nav.pop() }) {
        item {
            Note("Pairing installed a secret 16-byte key on your ring. The ring never gives it back, so this phone holds the only copy (encrypted by Android's keystore). If you get a new phone or reinstall the app, you'll need this key — otherwise the ring has to be factory-reset to pair again. Save it in your password manager.")
            Card {
                Text(
                    if (shown) (Repository.vault.load() ?: "—").chunked(4).joinToString(" ") else "•••• •••• •••• •••• •••• •••• •••• ••••",
                    fontFamily = FontFamily.Monospace,
                    fontSize = 16.sp,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 10.dp)) {
                    OutlinedButton(onClick = { shown = !shown }) { Text(if (shown) "Hide" else "Reveal") }
                    OutlinedButton(onClick = {
                        val cm = context.getSystemService(ClipboardManager::class.java)
                        cm.setPrimaryClip(ClipData.newPlainText("Ring key", Repository.vault.load() ?: ""))
                        Actions.toast(context, "Copied — paste it somewhere safe, then clear your clipboard")
                    }) { Text("Copy") }
                }
            }
        }
        item {
            SectionTitle("Danger zone")
            Card {
                Text("Factory-reset the ring", style = MaterialTheme.typography.titleSmall)
                Note("Erases the key, Bluetooth bonds and anything not yet synced from the ring, so you can set it up in the Oura app again. Data already on this phone stays.")
                Button(onClick = { reset = true }, colors = ButtonDefaults.buttonColors(containerColor = Palette.Bad, contentColor = Palette.Bg)) { Text("Factory reset…") }
                Spacer(Modifier.height(14.dp))
                Text("Forget this ring", style = MaterialTheme.typography.titleSmall)
                Note("Removes the key from this phone only. Without a saved copy you'll need a factory reset to pair again.")
                TextButton(onClick = { forget = true }) { Text("Forget ring", color = Palette.Bad) }
            }
        }
    }
    if (reset) {
        AlertDialog(
            onDismissRequest = { reset = false },
            title = { Text("Factory-reset your ring?") },
            text = { Text("Sync first — anything still only on the ring will be lost. The ring will forget this phone.") },
            confirmButton = {
                TextButton(onClick = {
                    reset = false
                    gate {
                        scope.launch {
                            RingManager.factoryReset(context)
                                .onSuccess { Actions.toast(context, "Ring reset. You can set it up in the Oura app, or pair it here again."); nav.pop() }
                                .onFailure { Actions.toast(context, "Reset failed: ${RingManager.readable(it)}") }
                        }
                    }
                }) { Text("Reset", color = Palette.Bad) }
            },
            dismissButton = { TextButton(onClick = { reset = false }) { Text("Cancel") } },
        )
    }
    if (forget) {
        AlertDialog(
            onDismissRequest = { forget = false },
            title = { Text("Forget the ring?") },
            text = { Text("Make sure you've saved the key. Without it, the ring must be factory-reset before it can pair with anything.") },
            confirmButton = { TextButton(onClick = { forget = false; RingManager.forgetRing(); nav.pop() }) { Text("Forget", color = Palette.Bad) } },
            dismissButton = { TextButton(onClick = { forget = false }) { Text("Cancel") } },
        )
    }
}

// ── diagnostics + about ──────────────────────────────────────────────────────

@Composable
fun DiagnosticsScreen(nav: Nav) {
    val lines by RingLog.flow.collectAsState()
    val context = LocalContext.current
    DetailScaffold("Diagnostics", onBack = { nav.pop() }, actions = {
        TextButton(onClick = {
            val cm = context.getSystemService(ClipboardManager::class.java)
            cm.setPrimaryClip(ClipData.newPlainText("Ring log", "core ${coreVersion()}\n" + RingLog.text()))
            Actions.toast(context, "Log copied")
        }) { Text("Copy") }
    }) {
        item { Note("Connection and sync log for this session. Copy it into a GitHub issue if something goes wrong — it contains no health data or keys.") }
        items(lines.reversed()) { l ->
            Text(l, fontFamily = FontFamily.Monospace, fontSize = 11.sp, color = Palette.TextDim, modifier = Modifier.padding(vertical = 1.dp))
        }
    }
}

@Composable
fun AboutScreen(nav: Nav) {
    DetailScaffold("About", onBack = { nav.pop() }) {
        item {
            Text("Ring for Android", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(vertical = 8.dp))
            Note("Version ${runCatching { Repository.app.packageManager.getPackageInfo(Repository.app.packageName, 0).versionName }.getOrNull() ?: "?"} · ${coreVersion()}")
            Text(if (Repository.prefs.cloud) ABOUT_CLOUD_TEXT else ABOUT_TEXT, style = MaterialTheme.typography.bodyMedium, color = Palette.TextDim)
        }
    }
}

const val ABOUT_CLOUD_TEXT = """
In this mode the Oura app keeps your ring, and this app is a different way to look at the same data.

How it works
• You sign in to your Oura account through Oura's official API (OAuth), using an API app you register yourself. The sign-in tokens stay on this phone, encrypted, and only ever go to Oura.
• Every score, contributor, sleep stage, stress and resilience level and VO₂ max you see is Oura's own — nothing is re-scored. The app adds its own views: any-date calendar, trends, sleep debt, bedtime window and the symptom radar.
• It reads a year back on the first sync, then re-reads the last ten days (Oura revises recent scores) every so often and whenever you open the app. Tags and workouts you log here stay on this phone; the Oura API can't write.

What it needs and can't do
• The Oura API requires an active Oura Membership.
• Data is only as fresh as your Oura account: the Oura app uploads from the ring when it syncs.
• Live heart rate, workout tracking from the ring and ring settings are only available in direct ring mode (Ring → Oura account → switch).
• Advisor, cardiovascular age, Health Radar and meals aren't in this view.

This is an independent project, not affiliated with or endorsed by Oura. Not a medical device.
"""

const val ABOUT_TEXT = """
This app talks to an Oura Ring (Gen 3, Ring 4 or Ring 5) directly over Bluetooth and keeps everything on your phone. No Oura account, membership or cloud.

How it works
• Bluetooth protocol, event decoders and analysis come from the open-source open_oura and open_health projects (MIT), which reverse-engineered the ring and verified it on a Ring 5.
• The ring itself records heart beats, HRV, skin temperature, blood oxygen, movement and its own sleep stages. This app downloads that history and computes everything else on the phone.
• Readiness, Sleep and Activity scores use Oura's contributor sets, Oura's published thresholds and the weights open_oura recovered. Import your Oura data export (Ring → Oura history & calibration) and every curve, weight, your activity goal and your step count are fitted to how Oura scored you — the screen shows the remaining error.
• Daytime stress and resilience follow Oura's published design (heart rate, HRV and finger temperature against your own baseline); with an import, their levels match your Oura history. Bedtime guidance and workout detection (walking, running, cycling and hiking guessed from movement, the ring's step events and heart rate) are this app's own.

What it can't do
• Oura Advisor (AI), Health Radar / blood-pressure signals, cardiovascular age, Oura's phone-side sleep staging and Real Steps models, automatic workout-type recognition, meals and glucose, Health Records and care services all depend on Oura's servers or proprietary models.
• Firmware updates. To update the ring's firmware, reset it and set it up in the Oura app, then pair it here again.
• Steps are estimated from movement intensity — calibrated to your own Oura step counts if you import your history.

This is an independent project, not affiliated with or endorsed by Oura. Not a medical device.
"""
