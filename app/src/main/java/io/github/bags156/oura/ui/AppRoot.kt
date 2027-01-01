@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.bags156.oura.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.Repository
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

enum class Tab(val label: String, val icon: ImageVector) {
    Today("Today", AppIcons.Today),
    Sleep("Sleep", AppIcons.Sleep),
    Activity("Activity", AppIcons.Activity),
    Health("Health", AppIcons.Health),
    Ring("Ring", AppIcons.Ring),
}

/** Screens pushed on top of the tabs. */
sealed interface Screen {
    data object Readiness : Screen
    data object Heart : Screen
    data object Live : Screen
    data object Workout : Screen
    data object Stress : Screen
    data class Trends(val metric: String) : Screen
    data object Resilience : Screen
    data object Symptoms : Screen
    data object HealthRadar : Screen
    data object Labs : Screen
    data class LabMarker(val key: String) : Screen
    data object Glucose : Screen
    data object CardioAge : Screen
    data object Profile : Screen
    data object Goals : Screen
    data object Data : Screen
    data object Key : Screen
    data object Diagnostics : Screen
    data object Features : Screen
    data object Locate : Screen
    data object About : Screen
    data object Pair : Screen
    data object BackgroundSync : Screen
    data object Calibration : Screen
    data object Calendar : Screen
    data object OuraAccount : Screen
    data object BodyBattery : Screen
    data object Compare : Screen
    data class WorkoutDetail(val id: Long) : Screen
}

/** Navigation + shared UI state handed to every screen. */
class Nav {
    var tab by mutableStateOf(Tab.Today)
    val stack = mutableStateListOf<Screen>()
    var dayIndex by mutableIntStateOf(0)
    /** Set once the user (or a debug extra) chose a day, so auto-pick leaves it alone. */
    var dayChosen = false
    private var autoPicked = false

    /**
     * Like the official app, "today" starts when you wake: before tonight's sleep is
     * analysed, open on the most recent day that has scores.
     */
    fun autoPick(view: AppView?) {
        if (autoPicked || dayChosen || view == null || view.days.isEmpty()) return
        autoPicked = true
        val first = view.days[0]
        if (first.readiness?.score == null && first.sleep == null && view.days.size > 1 && view.days[1].sleep != null) {
            dayIndex = 1
        }
    }

    fun push(s: Screen) {
        stack.add(s)
    }

    fun pop() {
        if (stack.isNotEmpty()) stack.removeAt(stack.lastIndex)
    }

    /** A date outside the recent window, loaded on demand (see [openDate]). */
    var archive by mutableStateOf<DayView?>(null)
    var loadingDate by mutableStateOf<String?>(null)
    var scope: CoroutineScope? = null
    /** A date to open once the view is loaded (debug extra). */
    var pendingDate: String? = null

    fun day(view: AppView?): DayView? =
        archive ?: view?.days?.getOrNull(dayIndex.coerceIn(0, ((view.days.size) - 1).coerceAtLeast(0)))

    /** Show `ymd` (YYYY-MM-DD) on the day screens: a recent day directly, any older
     *  one (ring data or imported Oura history) loaded from the core. */
    fun openDate(ymd: String, view: AppView?) {
        dayChosen = true
        val idx = view?.days?.indexOfFirst { it.ymd == ymd } ?: -1
        if (idx >= 0) {
            archive = null
            loadingDate = null
            dayIndex = idx
            return
        }
        val s = scope ?: return
        loadingDate = ymd
        s.launch {
            val d = Repository.dayDetail(ymd)
            if (loadingDate == ymd) {
                archive = d
                loadingDate = null
            }
        }
    }

    fun today() {
        archive = null
        loadingDate = null
        dayIndex = 0
    }

    fun older(view: AppView?) {
        dayChosen = true
        val a = archive
        if (a == null && view != null && dayIndex < view.days.size - 1) {
            dayIndex++
            return
        }
        val cur = (a ?: day(view))?.ymd ?: return
        runCatching { LocalDate.parse(cur).minusDays(1).toString() }.getOrNull()?.let { openDate(it, view) }
    }

    fun newer(view: AppView? = null) {
        dayChosen = true
        val a = archive
        if (a == null) {
            if (dayIndex > 0) dayIndex--
            return
        }
        val next = runCatching { LocalDate.parse(a.ymd).plusDays(1) }.getOrNull() ?: return
        if (!next.isAfter(LocalDate.now())) openDate(next.toString(), view)
    }

    fun canGoNewer(): Boolean = archive != null || dayIndex > 0
}

@Composable
fun AppRoot(nav: Nav = remember { Nav() }) {
    val view by Repository.view.collectAsState()
    nav.scope = rememberCoroutineScope()
    var onboarded by remember { mutableStateOf(Repository.prefs.onboarded || Repository.prefs.demoMode || Repository.vault.hasKey() || io.github.bags156.oura.data.OuraCloud.signedIn()) }

    if (!onboarded) {
        OnboardingScreen(onDone = { onboarded = true; Repository.prefs.onboarded = true })
        return
    }

    LaunchedEffect(view) {
        nav.autoPick(view)
        val pending = nav.pendingDate
        val v = view
        if (pending != null && v != null && v.hasData) {
            nav.pendingDate = null
            nav.openDate(pending, v)
        }
    }
    BackHandler(enabled = nav.stack.isNotEmpty()) { nav.pop() }
    BackHandler(enabled = nav.stack.isEmpty() && nav.tab != Tab.Today) { nav.tab = Tab.Today }
    BackHandler(enabled = nav.stack.isEmpty() && nav.tab == Tab.Today && (nav.archive != null || nav.loadingDate != null)) { nav.today() }

    val top = nav.stack.lastOrNull()
    if (top != null) {
        when (top) {
            Screen.Readiness -> ReadinessScreen(nav, view)
            Screen.Heart -> HeartScreen(nav, view)
            Screen.Live -> LiveScreen(nav)
            Screen.Workout -> WorkoutScreen(nav)
            Screen.Stress -> StressScreen(nav, view)
            is Screen.Trends -> TrendsScreen(nav, view, top.metric)
            Screen.Resilience -> ResilienceScreen(nav, view)
            Screen.Symptoms -> SymptomsScreen(nav, view)
            Screen.HealthRadar -> HealthRadarScreen(nav, view)
            Screen.Labs -> LabsScreen(nav, view)
            is Screen.LabMarker -> LabMarkerScreen(nav, view, top.key)
            Screen.Glucose -> GlucoseScreen(nav, view)
            Screen.CardioAge -> CardioAgeScreen(nav, view)
            Screen.Profile -> ProfileScreen(nav)
            Screen.Goals -> GoalsScreen(nav, view)
            Screen.Data -> DataScreen(nav)
            Screen.Key -> KeyScreen(nav)
            Screen.Diagnostics -> DiagnosticsScreen(nav)
            Screen.Features -> FeaturesScreen(nav)
            Screen.Locate -> LocateScreen(nav)
            Screen.About -> AboutScreen(nav)
            Screen.Pair -> PairScreen(onDone = { nav.pop() }, onCancel = { nav.pop() })
            Screen.BackgroundSync -> BackgroundSyncScreen(nav)
            Screen.Calibration -> CalibrationScreen(nav, view)
            Screen.Compare -> CompareScreen(nav)
            Screen.Calendar -> CalendarScreen(nav, view)
            Screen.OuraAccount -> OuraAccountScreen(nav, view)
            Screen.BodyBattery -> BodyBatteryScreen(nav, view)
            is Screen.WorkoutDetail -> WorkoutDetailScreen(nav, view, top.id)
        }
        return
    }

    Scaffold(
        containerColor = Palette.Bg,
        bottomBar = {
            NavigationBar(containerColor = Palette.Surface) {
                for (t in Tab.entries) {
                    NavigationBarItem(
                        selected = nav.tab == t,
                        onClick = { nav.tab = t },
                        icon = { Icon(t.icon, contentDescription = t.label) },
                        label = { Text(t.label) },
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = Palette.Text,
                            selectedTextColor = Palette.Text,
                            unselectedIconColor = Palette.TextFaint,
                            unselectedTextColor = Palette.TextFaint,
                            indicatorColor = Palette.SurfaceHi,
                        ),
                    )
                }
            }
        },
    ) { pad ->
        Box(Modifier.fillMaxSize().padding(pad)) {
            when (nav.tab) {
                Tab.Today -> TodayScreen(nav, view)
                Tab.Sleep -> SleepScreen(nav, view)
                Tab.Activity -> ActivityScreen(nav, view)
                Tab.Health -> HealthScreen(nav, view)
                Tab.Ring -> if (Repository.prefs.cloud) CloudRingScreen(nav, view) else RingScreen(nav, view)
            }
        }
    }
}
