package io.github.bags156.oura.signals

import io.github.bags156.oura.data.AppView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ReadinessSignalTest {
    private fun view(vararg days: JSONObject) = AppView(JSONObject().put("has_data", true).put("days", JSONArray(days.toList())))
    private fun day(ymd: String, score: Int?, label: String? = null, sleep: Int? = null, rest: Boolean = false) = JSONObject()
        .put("ymd", ymd)
        .put("readiness", if (score == null) JSONObject.NULL else JSONObject().put("score", score).put("label", label ?: JSONObject.NULL).put("rest_mode", rest))
        .put("sleep", if (sleep == null) JSONObject.NULL else JSONObject().put("score", sleep))

    @Test fun todaysScoreWithOurasLabel() {
        val s = ReadinessSignal.of(view(day("2026-12-18", 70), day("2026-12-19", 84, "Good", 78)), "2026-12-19")
        assertEquals("84", s.value)
        assertEquals("Good", s.detail)
        assertEquals("ok", s.state)
        assertEquals(0.84, s.progress!!, 1e-9)
    }

    @Test fun aLowDayNeedsAttention() {
        assertEquals("attention", ReadinessSignal.of(view(day("2026-12-19", 58, "Pay attention")), "2026-12-19").state)
        assertEquals("attention", ReadinessSignal.of(view(day("2026-12-19", 52)), "2026-12-19").state)
        assertEquals("ok", ReadinessSignal.of(view(day("2026-12-19", 66, "Fair")), "2026-12-19").state)
    }

    @Test fun yesterdayIsNotToday() {
        val s = ReadinessSignal.of(view(day("2026-12-18", 90, "Optimal")), "2026-12-19")
        assertEquals("—", s.value)
        assertEquals("idle", s.state)
        assertNull(s.progress)
        assertEquals("—", ReadinessSignal.of(null, "2026-12-19").value)
    }

    @Test fun restModeAndSleepFallback() {
        assertEquals("Rest mode", ReadinessSignal.of(view(day("2026-12-19", 75, "Good", rest = true)), "2026-12-19").detail)
        assertEquals("Sleep 81", ReadinessSignal.of(view(day("2026-12-19", 75, sleep = 81)), "2026-12-19").detail)
    }
}
