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
    var pairing by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var loadingDemo by remember { mutableStateOf(false) }
    if (pairing) {
        PairScreen(onDone = onDone, onCancel = { pairing = false })
        return
    }
    Surface(Modifier.fillMaxSize(), color = Palette.Bg) {
        Column(Modifier.fillMaxSize().padding(28.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.Center) {
            Spacer(Modifier.height(40.dp))
            ScoreRing(null, Palette.Readiness, "", size = 72.dp)
            Spacer(Modifier.height(24.dp))
            Text("Your ring, your data.", style = MaterialTheme.typography.headlineLarge)
            Spacer(Modifier.height(12.dp))
            Text(
                "This app reads your Oura Ring directly over Bluetooth — sleep, readiness, activity, heart rate, HRV, " +
                    "temperature and blood oxygen — and keeps it all on this phone. No account, no subscription, no cloud.",
                style = MaterialTheme.typography.bodyLarge,
                color = Palette.TextDim,
            )
            Spacer(Modifier.height(28.dp))
            Button(onClick = { pairing = true }, modifier = Modifier.fillMaxWidth()) { Text("Pair my ring") }
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = {
                    loadingDemo = true
                    scope.launch {
                        Repository.enterDemo()
                        loadingDemo = false
                        onDone()
                    }
                },
                enabled = !loadingDemo,
                modifier = Modifier.fillMaxWidth(),
            ) { Text(if (loadingDemo) "Generating demo data…" else "Explore with demo data first") }
            Spacer(Modifier.height(16.dp))
            Note("Pairing takes the ring over from the Oura app: you factory-reset it first, and the Oura app can't read it again until you reset it once more.")
        }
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
                    "Factory-reset the ring from the Oura app (your ring's settings → Factory reset). On a Ring 5 charging case you can also hold its button until the light changes — see Oura's support page.",
                    "Don't set the ring up in the Oura app again afterwards — that installs Oura's key and locks this app out.",
                    "Put the ring on its charger right next to this phone.",
                )
                Spacer(Modifier.height(8.dp))
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.clickable { useKey = !useKey }) {
                    androidx.compose.material3.Checkbox(checked = useKey, onCheckedChange = { useKey = it })
                    Text("I have a key from an earlier pairing with this app")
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
