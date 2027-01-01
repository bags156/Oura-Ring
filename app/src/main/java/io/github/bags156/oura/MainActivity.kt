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
import androidx.lifecycle.lifecycleScope
import io.github.bags156.oura.ui.AppRoot
import io.github.bags156.oura.ui.Nav
import io.github.bags156.oura.ui.Palette
import io.github.bags156.oura.ui.RingTheme
import io.github.bags156.oura.ui.Screen
import io.github.bags156.oura.ui.Tab
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val nav = Nav()
        if (BuildConfig.DEBUG) applyDebugExtras(nav)
        setContent {
            RingTheme {
                Surface(Modifier.fillMaxSize().safeDrawingPadding(), color = Palette.Bg) {
                    AppRoot(nav)
                }
            }
        }
    }

    /**
     * Debug builds only (used by scripts/screenshots.sh):
     * `--es demo 1` switches to demo data, `--es tab sleep` picks a tab,
     * `--es screen readiness` opens a screen, `--ei day 1` picks a day,
     * `--es source cloud` uses the Oura-account mode, `--es onboarding 1` shows the welcome.
     */
    private fun applyDebugExtras(nav: Nav) {
        val i = intent ?: return
        i.getStringExtra("source")?.let { Repository.prefs.source = it }
        if (i.getStringExtra("onboarding") != null) {
            Repository.prefs.demoMode = false
            Repository.prefs.onboarded = false
        }
        if (i.getStringExtra("demo") != null) {
            Repository.prefs.demoMode = true
            Repository.prefs.onboarded = true
            lifecycleScope.launch { Repository.enterDemo() }
        }
        i.getStringExtra("tab")?.let { t -> Tab.entries.firstOrNull { it.name.equals(t, ignoreCase = true) }?.let { nav.tab = it } }
        if (i.hasExtra("day")) {
            nav.dayIndex = i.getIntExtra("day", 0)
            nav.dayChosen = true
        }
        if (i.hasExtra("daysago")) {
            nav.pendingDate = java.time.LocalDate.now().minusDays(i.getIntExtra("daysago", 0).toLong()).toString()
        }
        when (i.getStringExtra("screen")) {
            "readiness" -> nav.push(Screen.Readiness)
            "heart" -> nav.push(Screen.Heart)
            "live" -> nav.push(Screen.Live)
            "workout" -> nav.push(Screen.Workout)
            "stress" -> nav.push(Screen.Stress)
            "trends" -> nav.push(Screen.Trends(i.getStringExtra("metric") ?: "readiness"))
            "resilience" -> nav.push(Screen.Resilience)
            "symptoms" -> nav.push(Screen.Symptoms)
            "radar" -> nav.push(Screen.HealthRadar)
            "labs" -> nav.push(Screen.Labs)
            "glucose" -> nav.push(Screen.Glucose)
            "cardioage" -> nav.push(Screen.CardioAge)
            "profile" -> nav.push(Screen.Profile)
            "goals" -> nav.push(Screen.Goals)
            "data" -> nav.push(Screen.Data)
            "features" -> nav.push(Screen.Features)
            "locate" -> nav.push(Screen.Locate)
            "about" -> nav.push(Screen.About)
            "pair" -> nav.push(Screen.Pair)
            "sync" -> nav.push(Screen.BackgroundSync)
            "calibration" -> nav.push(Screen.Calibration)
            "calendar" -> nav.push(Screen.Calendar)
            "diagnostics" -> nav.push(Screen.Diagnostics)
            "account" -> nav.push(Screen.OuraAccount)
            "battery" -> nav.push(Screen.BodyBattery)
        }
    }

    override fun onResume() {
        super.onResume()
        // Like the official app: opening the app pulls new data when it's been a while.
        val prefs = Repository.prefs
        if (prefs.cloud) {
            if (System.currentTimeMillis() / 1000 - prefs.lastCloudSyncUnix > 15 * 60) Repository.syncCloudAsync(this)
            return
        }
        val stale = System.currentTimeMillis() / 1000 - prefs.lastSyncUnix > 15 * 60
        if (stale && !prefs.demoMode && Repository.vault.hasKey() && RingScanner.hasPermissions(this) &&
            !RingManager.activity.value.busy && !WorkoutTracker.state.value.active
        ) {
            runCatching { RingService.start(this, RingService.ACTION_SYNC) }
        }
    }
}
