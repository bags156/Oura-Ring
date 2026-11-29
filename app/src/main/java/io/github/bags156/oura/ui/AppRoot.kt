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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.DayView
import io.github.bags156.oura.data.Repository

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

    fun day(view: AppView?): DayView? = view?.days?.getOrNull(dayIndex.coerceIn(0, ((view.days.size) - 1).coerceAtLeast(0)))

    fun older(view: AppView?) {
        dayChosen = true
        if (view != null && dayIndex < view.days.size - 1) dayIndex++
    }

    fun newer() {
        dayChosen = true
        if (dayIndex > 0) dayIndex--
    }
}

@Composable
fun AppRoot(nav: Nav = remember { Nav() }) {
    val view by Repository.view.collectAsState()
    var onboarded by remember { mutableStateOf(Repository.prefs.onboarded || Repository.prefs.demoMode || Repository.vault.hasKey()) }

    if (!onboarded) {
        OnboardingScreen(onDone = { onboarded = true; Repository.prefs.onboarded = true })
        return
    }

    LaunchedEffect(view) { nav.autoPick(view) }
    BackHandler(enabled = nav.stack.isNotEmpty()) { nav.pop() }
    BackHandler(enabled = nav.stack.isEmpty() && nav.tab != Tab.Today) { nav.tab = Tab.Today }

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
                Tab.Ring -> RingScreen(nav, view)
            }
        }
    }
}
