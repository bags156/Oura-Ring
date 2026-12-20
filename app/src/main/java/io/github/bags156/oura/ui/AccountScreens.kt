@file:OptIn(ExperimentalMaterial3Api::class)

package io.github.bags156.oura.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AccountExport
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.OuraCloud
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.points
import io.github.bags156.oura.data.str
import io.github.bags156.oura.ring.SyncScheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private fun copy(context: Context, text: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Oura", text))
    Actions.toast(context, "Copied")
}

private fun open(context: Context, url: String) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

/**
 * One-time setup: register a personal Oura API app, paste its ID and secret, sign in.
 * Calls [onSignedIn] after the sign-in (the first fetch then runs in the background).
 */
@Composable
fun CloudSetupCard(onSignedIn: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val cloud by OuraCloud.state.collectAsState()
    var id by remember { mutableStateOf(OuraCloud.clientId.orEmpty()) }
    var secret by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    val haveSecret = OuraCloud.hasCredentials()

    Card {
        Text("1 · Make your own Oura API app", style = MaterialTheme.typography.titleSmall)
        Note("Oura only lets apps read your data through an API app registered to your account. It's free and takes a minute. In the form, use any name and website, and paste this as the redirect URI:")
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(OuraCloud.REDIRECT_URI, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = { copy(context, OuraCloud.REDIRECT_URI) }) { Text("Copy") }
        }
        Note("Tick every data scope (daily, heart rate, personal, workout, session, tag, SpO₂, stress, ring configuration…).")
        OutlinedButton(onClick = { open(context, OuraCloud.PORTAL_URL) }) { Text("Open Oura's developer portal") }
    }
    Spacer(Modifier.height(10.dp))
    Card {
        Text("2 · Paste its client ID and secret", style = MaterialTheme.typography.titleSmall)
        OutlinedTextField(
            value = id,
            onValueChange = { id = it.trim() },
            label = { Text("Client ID") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(6.dp))
        OutlinedTextField(
            value = secret,
            onValueChange = { secret = it.trim() },
            label = { Text(if (haveSecret) "Client secret (saved — leave blank to keep)" else "Client secret") },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
            modifier = Modifier.fillMaxWidth(),
        )
        Note("Both stay on this phone, encrypted with the Android Keystore. They are only ever sent to Oura.")
    }
    Spacer(Modifier.height(10.dp))
    Card {
        Text("3 · Sign in with Oura", style = MaterialTheme.typography.titleSmall)
        Note("Your browser opens Oura's sign-in page. After you allow access it comes back here on its own (or tap “Back to the app”).")
        if (cloud.busy) {
            Text(cloud.detail.ifBlank { cloud.phase }, style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
            LinearProgressIndicator(Modifier.fillMaxWidth().padding(vertical = 6.dp), color = Palette.Readiness, trackColor = Palette.Line)
        }
        error?.let { Text(it, color = Palette.Warn, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = 4.dp)) }
        Button(
            onClick = {
                error = when {
                    id.isBlank() -> "Paste the client ID first."
                    secret.isBlank() && !haveSecret -> "Paste the client secret first."
                    secret.isBlank() && id != OuraCloud.clientId -> "Paste the client secret again (the client ID changed)."
                    else -> null
                }
                if (error == null) scope.launch {
                    if (secret.isNotBlank()) OuraCloud.saveCredentials(id, secret)
                    OuraCloud.signIn(context)
                        .onSuccess {
                            Repository.setSource("cloud")
                            Repository.prefs.onboarded = true
                            SyncScheduler.ensureScheduled(context)
                            Repository.syncCloudAsync(context)
                            onSignedIn()
                        }
                        .onFailure { error = OuraCloud.readable(it) }
                }
            },
            enabled = !cloud.busy,
            modifier = Modifier.fillMaxWidth(),
        ) { Text("Sign in with Oura") }
    }
    Spacer(Modifier.height(8.dp))
    Note("Oura requires an active Oura Membership for its API. Your first sync reads the last year; after that it checks every so often and whenever you open the app.")
}

/** Setup and status of the Oura account connection. */
@Composable
fun OuraAccountScreen(nav: Nav, view: AppView?) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = Repository.prefs
    val cloud by OuraCloud.state.collectAsState()
    var refresh by remember { mutableIntStateOf(0) }
    var confirmSignOut by remember { mutableStateOf(false) }
    var confirmRing by remember { mutableStateOf(false) }
    val signedIn = remember(refresh, cloud.busy) { OuraCloud.signedIn() }

    DetailScaffold("Oura account", onBack = { nav.pop() }) {
        if (!signedIn) {
            item {
                Spacer(Modifier.height(8.dp))
                Text("Use this app with the Oura app", style = MaterialTheme.typography.titleLarge)
                Note("The Oura app keeps your ring and does the measuring. This app reads your scores, sleep stages, heart rate, stress and more from your Oura account and shows them here.")
                Spacer(Modifier.height(8.dp))
            }
            item { CloudSetupCard(onSignedIn = { refresh++ }) }
        } else {
            item {
                Spacer(Modifier.height(8.dp))
                Card {
                    Text("Connected to Oura", style = MaterialTheme.typography.titleMedium, color = Palette.Good)
                    OuraCloud.email?.let { Note(it) }
                    CloudSyncStatusLine()
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { Repository.syncCloudAsync(context) }, enabled = !cloud.busy && !prefs.demoMode) { Text("Sync now") }
                        OutlinedButton(onClick = { Repository.syncCloudAsync(context, full = true) }, enabled = !cloud.busy && !prefs.demoMode) { Text("Re-read history") }
                    }
                    if (prefs.demoMode) Note("You're looking at demo data — turn demo off on the Ring tab to see yours.")
                }
            }
            item {
                val st = remember(cloud.busy, refresh) { Repository.cloudStatusJson() }
                val last = st.optJSONObject("last")
                SectionTitle("Stored on this phone")
                Card {
                    KeyValue("Days", last?.optInt("days")?.toString() ?: "—")
                    KeyValue("From", last?.optString("first_ymd")?.takeIf { it.isNotBlank() && it != "null" }?.let { Fmt.dayTitle(it) } ?: "—")
                    KeyValue("Nights with stages", last?.optInt("nights")?.toString() ?: "—")
                    val hr = st.optJSONObject("collections")?.optInt("heartrate") ?: 0
                    KeyValue("Heart-rate readings", if (hr > 0) Fmt.steps(hr.toDouble()) else "—")
                    OuraCloud.grantedScopes?.let { Note("Access: $it") }
                }
            }
            item {
                SectionTitle("History")
                Card {
                    Text("How far back the first sync reads", style = MaterialTheme.typography.titleSmall)
                    var days by remember { mutableIntStateOf(prefs.cloudBackfillDays) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (d in listOf(90, 365, 730, 1825)) {
                            FilterChip(
                                selected = days == d,
                                onClick = { days = d; prefs.cloudBackfillDays = d },
                                label = { Text(if (d < 365) "$d days" else "${d / 365} yr") },
                            )
                        }
                    }
                    Note("Takes effect with “Re-read history”. Longer histories make trends and the calendar go further back.")
                }
            }
            item {
                SectionTitle("Account")
                MenuRow(AppIcons.Close, "Sign out", "Stop reading from Oura. Data already here stays until you clear it.") { confirmSignOut = true }
            }
        }
        item {
            SectionTitle("Ring connection")
            Card {
                Text("Connect to the ring directly instead", style = MaterialTheme.typography.titleSmall)
                Note("This app can also talk to the ring over Bluetooth without the Oura app — but then the Oura app can't use the ring. Most people should stay with their Oura account.")
                OutlinedButton(onClick = { confirmRing = true }) { Text("Switch to direct ring mode") }
            }
            Spacer(Modifier.height(32.dp))
        }
    }
    if (confirmSignOut) {
        AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            title = { Text("Sign out of Oura?") },
            text = { Text("This app stops syncing. Your Oura account and the Oura app aren't affected.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmSignOut = false
                    scope.launch {
                        OuraCloud.signOut()
                        SyncScheduler.ensureScheduled(context)
                        refresh++
                    }
                }) { Text("Sign out") }
            },
            dismissButton = { TextButton(onClick = { confirmSignOut = false }) { Text("Cancel") } },
        )
    }
    if (confirmRing) {
        AlertDialog(
            onDismissRequest = { confirmRing = false },
            title = { Text("Switch to direct ring mode?") },
            text = { Text("The app will show data it reads from the ring itself. Pairing means factory-resetting the ring, after which the Oura app can't read it until it's reset again. You can switch back here any time.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmRing = false
                    scope.launch {
                        Repository.setSource("ring")
                        SyncScheduler.ensureScheduled(context)
                        nav.pop()
                    }
                }) { Text("Switch") }
            },
            dismissButton = { TextButton(onClick = { confirmRing = false }) { Text("Cancel") } },
        )
    }
}

@Composable
fun CloudSyncStatusLine() {
    val cloud by OuraCloud.state.collectAsState()
    val prefs = Repository.prefs
    if (cloud.busy) {
        Column(Modifier.fillMaxWidth().padding(bottom = 6.dp)) {
            Text(listOf(cloud.phase, cloud.detail).filter { it.isNotBlank() }.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
            val p = cloud.progress
            if (p != null) {
                LinearProgressIndicator(progress = { p }, modifier = Modifier.fillMaxWidth().padding(top = 4.dp), color = Palette.Readiness, trackColor = Palette.Line)
            } else {
                LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 4.dp), color = Palette.Readiness, trackColor = Palette.Line)
            }
        }
    } else if (!prefs.demoMode && OuraCloud.signedIn()) {
        val err = prefs.lastCloudError
        Text(
            when {
                err != null -> "Last sync failed: $err"
                prefs.lastCloudSyncUnix == 0L -> "Not synced yet"
                else -> "Synced with Oura ${Fmt.ago(prefs.lastCloudSyncUnix)}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = if (err != null) Palette.Warn else Palette.TextFaint,
            modifier = Modifier.padding(bottom = 6.dp),
        )
    }
}

/** The Ring tab when the Oura app owns the ring: what Oura reports about it. */
@Composable
fun CloudRingScreen(nav: Nav, view: AppView?) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = Repository.prefs
    val cloud by OuraCloud.state.collectAsState()
    val device = view?.device
    val signedIn = remember(cloud.busy) { OuraCloud.signedIn() }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
        item { Text("Ring", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(vertical = 12.dp)) }
        item {
            Card {
                if (!signedIn && !prefs.demoMode) {
                    Text("Not connected to Oura", style = MaterialTheme.typography.titleMedium)
                    Note("Sign in to your Oura account to see your data here.")
                    Button(onClick = { nav.push(Screen.OuraAccount) }) { Text("Set up") }
                } else {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Oura Ring", style = MaterialTheme.typography.titleMedium)
                            val bits = listOfNotNull(
                                device.str("hardware")?.replace('_', ' '),
                                device.num("size")?.let { "size ${it.toInt()}" },
                                device.str("color")?.replace('_', ' '),
                            )
                            Note(if (bits.isEmpty()) "Managed by the Oura app" else bits.joinToString(" · "))
                        }
                        val pct = device.num("battery_pct")?.toInt()
                        Column(horizontalAlignment = Alignment.End) {
                            Text(pct?.let { "$it%" } ?: "—", style = MaterialTheme.typography.headlineSmall, color = batteryColor(pct))
                            Text(
                                device.num("battery_at_unix")?.let { "battery · ${Fmt.ago(it.toLong())}" } ?: "battery",
                                style = MaterialTheme.typography.labelSmall,
                                color = Palette.TextDim,
                            )
                        }
                    }
                    CloudSyncStatusLine()
                    Button(onClick = { Actions.syncNow(context) }, enabled = !cloud.busy) { Text("Sync now") }
                    Note("Your ring syncs with the Oura app; this app then reads from your Oura account. Open the Oura app now and then so it uploads the latest.")
                }
            }
        }
        item {
            val hist = device?.arr("battery_history").points()
            if (hist.size > 2) {
                SectionTitle("Battery")
                Card {
                    LineChart(hist, Palette.Good, height = 90.dp, minY = 0.0, maxY = 100.0)
                    Note("Last 14 days, as reported to Oura")
                }
            }
        }
        item {
            val fw = device.str("firmware")
            if (fw != null) {
                SectionTitle("Ring details")
                Card {
                    KeyValue("Firmware", fw)
                    KeyValue("Days of data", Fmt.steps(device.num("days_of_data")))
                }
            }
        }
        item { SectionTitle("Data source") }
        item {
            MenuRow(AppIcons.Ring, "Oura account", if (signedIn) OuraCloud.email ?: "Connected" else "Not signed in") { nav.push(Screen.OuraAccount) }
        }
        item { MenuRow(AppIcons.Refresh, "Background sync", if (prefs.backgroundSync) "Every ${prefs.syncIntervalMin} minutes" else "Off") { nav.push(Screen.BackgroundSync) } }
        if (signedIn) item {
            MenuRow(AppIcons.Check, "This app vs Oura", "What this app would calculate without the Oura app, next to Oura's numbers") {
                nav.push(Screen.Compare)
            }
        }
        if (signedIn) item {
            MenuRow(AppIcons.Tag, "Share my data", "Your downloaded Oura scores and sleep as one file, to save or send") {
                scope.launch {
                    val export = withContext(Dispatchers.IO) {
                        runCatching { AccountExport.write(Repository.cloudJournalPath, java.io.File(context.cacheDir, "exports")) }
                    }.getOrNull()
                    when {
                        export == null -> Actions.toast(context, "Couldn't build the file. Try syncing first.")
                        export.documents == 0 -> Actions.toast(context, "Nothing downloaded yet. Sync with Oura first.")
                        else -> {
                            Actions.toast(context, "${export.days} days, ${export.first} to ${export.last}")
                            shareFile(context, export.file, "application/json")
                        }
                    }
                }
            }
        }
        item { SectionTitle("You") }
        item { MenuRow(AppIcons.Activity, "Goals & units", "Step goal, imperial/metric · activity target comes from Oura") { nav.push(Screen.Goals) } }
        item { MenuRow(AppIcons.Info, "Diagnostics", "Sync log") { nav.push(Screen.Diagnostics) } }
        item { MenuRow(AppIcons.Info, "About", "How this app works, what it can't do") { nav.push(Screen.About) } }
        item {
            SectionTitle("Demo")
            Card {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Demo data", style = MaterialTheme.typography.titleSmall)
                        Note("Explore the app with a year of generated Oura data. Your account's data is untouched.")
                    }
                    Switch(checked = prefs.demoMode, onCheckedChange = { on ->
                        scope.launch {
                            if (on) Repository.enterDemo() else Repository.leaveDemo()
                            nav.dayIndex = 0
                            SyncScheduler.ensureScheduled(context)
                            if (!on) Repository.syncCloudAsync(context)
                        }
                    })
                }
            }
            Spacer(Modifier.height(32.dp))
        }
    }
}

/** Hands [file] to Android's share sheet (save to Files, Drive, or send it). */
private fun shareFile(context: Context, file: java.io.File, mime: String) {
    val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    context.startActivity(
        Intent.createChooser(
            Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            "Share your Oura data",
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}
