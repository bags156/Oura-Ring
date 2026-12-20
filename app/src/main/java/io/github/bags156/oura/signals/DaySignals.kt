package io.github.bags156.oura.signals

import io.github.bags156.oura.data.ActivityView
import io.github.bags156.oura.data.AppView
import io.github.bags156.oura.data.Score
import java.util.Locale
import kotlin.math.roundToInt

/** One row of the launcher's signals contract. */
data class DaySignal(val id: String, val title: String, val value: String, val detail: String?, val state: String, val progress: Double?)

/**
 * Today's readiness, sleep, activity and steps for the launcher, in that order. Pure, so it's tested
 * without a phone. Contract: https://github.com/bags156/Launcher/blob/main/docs/signals.md
 */
object DaySignals {
    private const val NOT_YET = "Not synced yet today"

    /** [today] is the local date as yyyy-MM-dd, the format of [io.github.bags156.oura.data.DayView.ymd]. */
    fun of(view: AppView?, today: String): List<DaySignal> {
        val day = view?.days?.firstOrNull { it.ymd == today }
        val readiness = ReadinessSignal.of(view, today)
        val sleep = day?.sleep
        return listOf(
            DaySignal(ReadinessSignal.ID, ReadinessSignal.TITLE, readiness.value, readiness.detail, readiness.state, readiness.progress),
            // Sleep: the night's total is more telling than a second "Good".
            score("sleep", "Sleep", sleep?.score, sleep?.totalMin?.let(::duration)),
            score("activity", "Activity", day?.activity?.score, day?.activity?.activeKcal?.let { "${it.roundToInt()} cal" }),
            steps(day?.activity),
        )
    }

    /** Low scores aren't marked: the launcher keeps red for things to fix, like an unlocked car. */
    private fun score(id: String, title: String, s: Score?, detail: String?): DaySignal {
        val score = s?.score ?: return DaySignal(id, title, "—", NOT_YET, "idle", null)
        val label = s.label?.trim()?.takeIf { it.isNotEmpty() }
        return DaySignal(id, title, score.toString(), detail ?: label, "ok", score.coerceIn(0, 100) / 100.0)
    }

    private fun steps(a: ActivityView?): DaySignal {
        val steps = a?.steps?.roundToInt() ?: return DaySignal("steps", "Steps", "—", NOT_YET, "idle", null)
        val goal = a.stepGoal?.roundToInt()?.takeIf { it > 0 }
        val detail = when {
            goal == null -> null
            steps >= goal -> "Goal met"
            else -> "Goal ${grouped(goal)}"
        }
        return DaySignal("steps", "Steps", grouped(steps), detail, "ok", goal?.let { (steps.toDouble() / it).coerceIn(0.0, 1.0) })
    }

    private fun grouped(n: Int): String = String.format(Locale.US, "%,d", n)

    /** 432 minutes → "7h 12m". */
    private fun duration(minutes: Double): String {
        val m = minutes.roundToInt().coerceAtLeast(0)
        return if (m < 60) "${m}m" else "${m / 60}h ${m % 60}m"
    }
}
