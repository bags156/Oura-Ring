package io.github.bags156.oura

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import io.github.bags156.oura.ble.RingScanner
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.ring.RingManager
import io.github.bags156.oura.ring.RingService
import io.github.bags156.oura.ring.WorkoutTracker
import io.github.bags156.oura.ui.AppRoot
import io.github.bags156.oura.ui.Palette
import io.github.bags156.oura.ui.RingTheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            RingTheme {
                Surface(Modifier.fillMaxSize().safeDrawingPadding(), color = Palette.Bg) {
                    AppRoot()
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        // Like the official app: opening the app pulls new data when it's been a while.
        val prefs = Repository.prefs
        val stale = System.currentTimeMillis() / 1000 - prefs.lastSyncUnix > 15 * 60
        if (stale && !prefs.demoMode && Repository.vault.hasKey() && RingScanner.hasPermissions(this) &&
            !RingManager.activity.value.busy && !WorkoutTracker.state.value.active
        ) {
            runCatching { RingService.start(this, RingService.ACTION_SYNC) }
        }
    }
}
