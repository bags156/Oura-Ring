package io.github.bags156.oura.signals

import io.github.bags156.oura.data.AppView

/**
 * Today's readiness as one row of the launcher's signals contract. Pure, so it's tested without
 * a phone. Contract: https://github.com/bags156/Launcher/blob/main/docs/signals.md
 */
data class ReadinessSignal(val value: String, val detail: String?, val state: String, val progress: Double?) {
    companion object {
        const val ID = "readiness"
        const val TITLE = "Readiness"

        /** [today] is the local date as yyyy-MM-dd, the format of [io.github.bags156.oura.data.DayView.ymd]. */
        fun of(view: AppView?, today: String): ReadinessSignal {
            val day = view?.days?.firstOrNull { it.ymd == today }
            val readiness = day?.readiness
            val score = readiness?.score ?: return ReadinessSignal("—", "Not synced yet today", "idle", null)
            val label = readiness.label?.trim()?.takeIf { it.isNotEmpty() }
            val detail = when {
                readiness.restMode -> "Rest mode"
                label != null -> label
                else -> day.sleep?.score?.score?.let { "Sleep $it" }
            }
            // Oura's "Pay attention" band; everything else is a normal day.
            val low = label.equals("Pay attention", ignoreCase = true) || score < 60
            return ReadinessSignal(score.toString(), detail, if (low) "attention" else "ok", score.coerceIn(0, 100) / 100.0)
        }
    }
}
