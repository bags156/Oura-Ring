package io.github.bags156.oura.signals

import io.github.bags156.oura.data.AppView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DaySignalsTest {
    private fun view(vararg days: JSONObject) = AppView(JSONObject().put("has_data", true).put("days", JSONArray(days.toList())))

    private fun day() = JSONObject()
        .put("ymd", "2026-12-19")
        .put("readiness", JSONObject().put("score", 81).put("label", "Good"))
        .put("sleep", JSONObject().put("score", 84).put("label", "Good").put("total_min", 432.0))
        .put("activity", JSONObject().put("score", 72).put("label", "Good").put("steps", 6240.0).put("step_goal", 8000.0).put("active_kcal", 311.6))

    @Test fun fourNumbersInOrder() {
        val rows = DaySignals.of(view(day()), "2026-12-19")
        assertEquals(listOf("readiness", "sleep", "activity", "steps"), rows.map { it.id })
        assertEquals(listOf("Readiness", "Sleep", "Activity", "Steps"), rows.map { it.title })
        assertEquals(listOf("81", "84", "72", "6,240"), rows.map { it.value })
        assertEquals(listOf("Good", "7h 12m", "312 cal", "Goal 8,000"), rows.map { it.detail })
        assertEquals(0.78, rows[3].progress!!, 1e-9)
    }

    @Test fun stepGoalMetAndLowScores() {
        val d = day()
        d.getJSONObject("activity").put("steps", 9100.0).put("score", 40)
        d.getJSONObject("sleep").put("score", 55).put("label", "Pay attention")
        val rows = DaySignals.of(view(d), "2026-12-19").associateBy { it.id }
        assertEquals("Goal met", rows.getValue("steps").detail)
        assertEquals(1.0, rows.getValue("steps").progress!!, 1e-9)
        assertEquals("attention", rows.getValue("sleep").state)
        // A low activity score isn't flagged: it fills in through the day.
        assertEquals("ok", rows.getValue("activity").state)
    }

    @Test fun nothingYetToday() {
        val rows = DaySignals.of(view(day().put("ymd", "2026-12-18")), "2026-12-19")
        assertEquals(4, rows.size)
        rows.forEach {
            assertEquals("—", it.value)
            assertEquals("idle", it.state)
            assertNull(it.progress)
        }
        assertEquals(4, DaySignals.of(null, "2026-12-19").size)
    }

    @Test fun missingDetailsFallBackToTheLabel() {
        val d = JSONObject().put("ymd", "2026-12-19")
            .put("sleep", JSONObject().put("score", 77).put("label", "Good"))
            .put("activity", JSONObject().put("score", 65).put("label", "Fair").put("steps", 120.0))
        val rows = DaySignals.of(view(d), "2026-12-19").associateBy { it.id }
        assertEquals("Good", rows.getValue("sleep").detail)
        assertEquals("Fair", rows.getValue("activity").detail)
        assertEquals("120", rows.getValue("steps").value)
        assertNull(rows.getValue("steps").detail)
        assertNull(rows.getValue("steps").progress)
    }
}
