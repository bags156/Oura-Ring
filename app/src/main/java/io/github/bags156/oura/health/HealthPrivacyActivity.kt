package io.github.bags156.oura.health

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.ui.RingTheme

/** Shown by Health Connect when you ask how this app uses health data. */
class HealthPrivacyActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            RingTheme {
                Surface(Modifier.fillMaxSize()) {
                    Column(Modifier.padding(24.dp).verticalScroll(rememberScrollState())) {
                        Text("How this app uses health data", style = MaterialTheme.typography.headlineSmall)
                        Text(
                            "\nThis app reads your Oura ring directly over Bluetooth and keeps everything on this phone. " +
                                "It has no account, no cloud service and no analytics.\n\n" +
                                "When you turn on Health Connect it only WRITES data: sleep sessions and stages, heart rate, " +
                                "resting heart rate, HRV, blood oxygen, breathing rate, steps, active calories, distance, " +
                                "workouts and VO₂ max — so other health apps on this phone can use them. It never reads " +
                                "anything back from Health Connect.\n\nYou can revoke access at any time in Health Connect.",
                            style = MaterialTheme.typography.bodyLarge,
                        )
                        Button(onClick = { finish() }, modifier = Modifier.padding(top = 24.dp)) { Text("Close") }
                    }
                }
            }
        }
    }
}
