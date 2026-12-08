@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package io.github.bags156.oura.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.ble.FoundDevice
import io.github.bags156.oura.ble.RingScanner
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.ring.KeyVault
import io.github.bags156.oura.ring.RingManager
import io.github.bags156.oura.ring.RingService
import io.github.bags156.oura.ring.SyncScheduler
import kotlinx.coroutines.launch

@Composable
fun OnboardingScreen(onDone: () -> Unit) {
    var step by remember { mutableStateOf("welcome") }
    val scope = rememberCoroutineScope()
    var loadingDemo by remember { mutableStateOf(false) }
    if (step == "pair") {
        PairScreen(
            onDone = {
                scope.launch { Repository.setSource("ring") }
                onDone()
            },
            onCancel = { step = "welcome" },
        )
        return
    }
    Surface(Modifier.fillMaxSize(), color = Palette.Bg) {
        Column(Modifier.fillMaxSize().padding(horizontal = 24.dp).verticalScroll(rememberScrollState())) {
            Spacer(Modifier.height(36.dp))
            if (step == "cloud") {
                CloudOnboarding(onBack = { step = "welcome" }, onDone = onDone)
            } else {
                WelcomeChoices(
                    loadingDemo = loadingDemo,
                    onCloud = { step = "cloud" },
                    onPair = { step = "pair" },
                    onDemo = {
                        loadingDemo = true
                        scope.launch {
                            Repository.setSource("cloud")
                            Repository.enterDemo()
                            loadingDemo = false
                            onDone()
                        }
                    },
                )
            }
            Spacer(Modifier.height(32.dp))
        }
    }
}

@Composable
private fun CloudOnboarding(onBack: () -> Unit, onDone: () -> Unit) {
    Column {
        TextButton(onClick = onBack) { Text("‹ Back") }
        Text("Connect your Oura account", style = MaterialTheme.typography.headlineMedium)
        Spacer(Modifier.height(8.dp))
        Text(
            "Keep wearing your ring with the Oura app as usual. This app reads the same numbers from your Oura account and shows them here.",
            style = MaterialTheme.typography.bodyLarge,
            color = Palette.TextDim,
        )
        Spacer(Modifier.height(16.dp))
        CloudSetupCard(onSignedIn = onDone)
    }
}

@Composable
private fun WelcomeChoices(loadingDemo: Boolean, onCloud: () -> Unit, onPair: () -> Unit, onDemo: () -> Unit) {
    Column {
        RingMark(64.dp)
        Spacer(Modifier.height(24.dp))
        Text("Your Oura data, your way.", style = MaterialTheme.typography.headlineLarge)
        Spacer(Modifier.height(12.dp))
        Text(
            "Readiness, sleep, activity, heart rate, stress and trends — in a cleaner, faster app, with every day you've ever recorded a tap away.",
            style = MaterialTheme.typography.bodyLarge,
            color = Palette.TextDim,
        )
        Spacer(Modifier.height(28.dp))
        Card(onClick = onCloud) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Use with the Oura app", style = MaterialTheme.typography.titleMedium)
                    Note("Recommended. The Oura app keeps the ring; this app shows your Oura scores. Needs an Oura Membership.")
                }
                Pill("Recommended", Palette.Readiness)
            }
        }
        Spacer(Modifier.height(10.dp))
        Card(onClick = onPair) {
            Text("Connect to the ring directly", style = MaterialTheme.typography.titleMedium)
            Note("No account or subscription: this app reads the ring over Bluetooth and scores everything itself. The Oura app can't use the ring at the same time.")
        }
        Spacer(Modifier.height(10.dp))
        TextButton(
            onClick = onDemo,
            enabled = !loadingDemo,
            modifier = Modifier.fillMaxWidth(),
        ) { Text(if (loadingDemo) "Generating demo data…" else "Look around with demo data first") }
    }
}

private enum class PairStep { Intro, Scan, Working, Done, Failed }

@Composable
fun PairScreen(onDone: () -> Unit, onCancel: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val gate = rememberBluetoothGate()
    val activity by RingManager.activity.collectAsState()
    var step by remember { mutableStateOf(PairStep.Intro) }
    var keyInput by remember { mutableStateOf("") }
    var useKey by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var serial by remember { mutableStateOf<String?>(null) }
    val found = remember { mutableStateMapOf<String, FoundDevice>() }

    fun pair(d: FoundDevice) {
        step = PairStep.Working
        scope.launch {
            RingManager.pair(context, d.device, if (useKey) keyInput.trim() else null)
                .onSuccess {
                    serial = it.serial
                    step = PairStep.Done
                    SyncScheduler.ensureScheduled(context)
                    RingService.start(context, RingService.ACTION_SYNC)
                }
                .onFailure {
                    error = RingManager.readable(it)
                    step = PairStep.Failed
                }
        }
    }

    if (step == PairStep.Scan) {
        LaunchedEffect(Unit) {
            runCatching { RingScanner.scan(context).collect { found[it.address] = it } }
                .onFailure { error = it.message; step = PairStep.Failed }
        }
    }

    DetailScaffold("Pair your ring", onBack = onCancel) {
        when (step) {
            PairStep.Intro -> item {
                Text("Before you start", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(vertical = 8.dp))
                Checklist(
                    "Open the Oura app and sync one last time. Your history stays in your Oura account.",
                    "Factory-reset the ring from the Oura app (your ring's settings → Factory reset).",
                    "Don't set the ring up in the Oura app again afterwards — that installs Oura's key and locks this app out.",
                    "Put the ring on its charger right next to this phone.",
                )
                Spacer(Modifier.height(8.dp))
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { useKey = !useKey }) {
                    androidx.compose.material3.Checkbox(checked = useKey, onCheckedChange = { useKey = it })
                    Text("I have a key from an earlier pairing with this app", style = MaterialTheme.typography.bodyMedium)
                }
                if (useKey) {
                    OutlinedTextField(
                        keyInput,
                        { keyInput = it.filter { c -> c.isLetterOrDigit() } },
                        label = { Text("Ring key (32 hex characters)") },
                        singleLine = true,
                        isError = keyInput.isNotEmpty() && !KeyVault.isValid(keyInput),
                    )
                    Note("Re-installing the same key keeps your history tied to the same ring. The ring still has to be factory-reset first.")
                }
                Button(
                    onClick = { gate { error = null; found.clear(); step = PairStep.Scan } },
                    enabled = !useKey || KeyVault.isValid(keyInput),
                    modifier = Modifier.padding(top = 12.dp),
                ) { Text("Find my ring") }
            }
            PairStep.Scan -> {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 10.dp)) {
                        CircularProgressIndicator(Modifier.padding(end = 12.dp), strokeWidth = 2.dp)
                        Text("Looking for rings nearby…")
                    }
                    Note("Tap your ring to pair. If yours doesn't show up, take it off the charger and put it back, or tap the charger.")
                }
                for (d in found.values.sortedByDescending { it.rssi }) {
                    item {
                        Card(Modifier.padding(vertical = 4.dp), onClick = { pair(d) }) {
                            Text(d.name ?: "Oura ring", style = MaterialTheme.typography.titleSmall)
                            Note("${d.address} · signal ${d.rssi} dBm")
                        }
                    }
                }
            }
            PairStep.Working -> item {
                Column(Modifier.fillMaxWidth().padding(vertical = 30.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    CircularProgressIndicator()
                    Spacer(Modifier.height(16.dp))
                    Text(activity.detail.ifBlank { "Pairing…" }, style = MaterialTheme.typography.titleMedium)
                    Note("Android may ask you to confirm Bluetooth pairing — accept it.")
                }
            }
            PairStep.Done -> item {
                Column(Modifier.fillMaxWidth().padding(vertical = 20.dp)) {
                    Text("Paired", style = MaterialTheme.typography.headlineMedium, color = Palette.Good)
                    Note("Ring ${serial ?: ""} now belongs to this phone. Your first sync is running — the ring keeps about a week of data, and sleep appears after your next night.")
                    if (activity.busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(vertical = 8.dp), color = Palette.Readiness, trackColor = Palette.Line)
                    if (activity.busy) Note(activity.detail)
                    Banner("Back up your ring key (Ring → Ring key). It's the only copy.", Palette.Warn)
                    Text("A few details for accurate calories and VO₂ max:", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 12.dp))
                    QuickProfile()
                    Button(onClick = onDone, modifier = Modifier.fillMaxWidth().padding(top = 12.dp)) { Text("Done") }
                }
            }
            PairStep.Failed -> item {
                Column(Modifier.fillMaxWidth().padding(vertical = 20.dp)) {
                    Text("Couldn't pair", style = MaterialTheme.typography.headlineSmall, color = Palette.Bad)
                    Text(error ?: "Unknown error", color = Palette.TextDim, modifier = Modifier.padding(vertical = 8.dp))
                    Checklist(
                        "Is the ring factory-reset? A ring still set up with the Oura app refuses a new key.",
                        "Keep it on the charger next to the phone; Bluetooth on, Oura app closed.",
                        "If Android shows the ring under Settings → Bluetooth from an earlier attempt, forget it there and retry.",
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 8.dp)) {
                        Button(onClick = { error = null; found.clear(); step = PairStep.Scan }) { Text("Try again") }
                        TextButton(onClick = onCancel) { Text("Cancel") }
                    }
                }
            }
        }
    }
}

@Composable
private fun Checklist(vararg items: String) {
    items.forEachIndexed { i, t ->
        Row(Modifier.padding(vertical = 6.dp)) {
            Text("${i + 1}.", fontWeight = FontWeight.Bold, color = Palette.Readiness, modifier = Modifier.width(24.dp))
            Text(t, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun QuickProfile() {
    val scope = rememberCoroutineScope()
    val initial = remember { runCatching { Repository.profile() }.getOrDefault(io.github.bags156.oura.data.Profile()) }
    var age by remember { mutableStateOf(initial.age.toInt().toString()) }
    var sex by remember { mutableStateOf(initial.sex) }
    var weight by remember {
        mutableStateOf(if (Repository.prefs.imperial) (initial.weightKg * 2.20462).toInt().toString() else initial.weightKg.toInt().toString())
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 6.dp)) {
        for ((k, l) in listOf("M" to "Male", "F" to "Female")) {
            androidx.compose.material3.FilterChip(selected = sex == k, onClick = { sex = k }, label = { Text(l) })
        }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(age, { age = it.filter(Char::isDigit) }, label = { Text("Age") }, singleLine = true, modifier = Modifier.weight(1f))
        OutlinedTextField(weight, { weight = it.filter(Char::isDigit) }, label = { Text(if (Repository.prefs.imperial) "Weight (lb)" else "Weight (kg)") }, singleLine = true, modifier = Modifier.weight(1f))
    }
    TextButton(onClick = {
        val w = weight.toDoubleOrNull()
        val kg = w?.let { if (Repository.prefs.imperial) it / 2.20462 else it }?.takeIf { it in 30.0..300.0 } ?: initial.weightKg
        scope.launch { Repository.saveProfile(initial.copy(sex = sex, age = age.toDoubleOrNull()?.coerceIn(13.0, 110.0) ?: initial.age, weightKg = kg)) }
    }) { Text("Save details") }
}
