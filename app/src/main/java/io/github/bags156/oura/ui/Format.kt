package io.github.bags156.oura.ui

import io.github.bags156.oura.data.Repository
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

object Fmt {
    private val zone: ZoneId get() = ZoneId.systemDefault()
    private val timeFmt: DateTimeFormatter get() = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(Locale.getDefault())
    private val imperial: Boolean get() = Repository.prefs.imperial

    fun dur(min: Double?): String {
        if (min == null) return "—"
        val m = min.roundToInt()
        return if (m >= 60) "${m / 60}h ${m % 60}m" else "${m}m"
    }

    fun clock(unix: Double?): String =
        if (unix == null) "—" else timeFmt.format(Instant.ofEpochMilli((unix * 1000).toLong()).atZone(zone))

    /** Local hour-of-day (e.g. 22.75) as a clock time. */
    fun hourOfDay(h: Double?): String {
        if (h == null) return "—"
        val norm = ((h % 24) + 24) % 24
        val hh = norm.toInt()
        val mm = ((norm - hh) * 60).roundToInt().coerceIn(0, 59)
        return timeFmt.format(java.time.LocalTime.of(hh, mm))
    }

    fun dayTitle(ymd: String): String {
        val d = runCatching { LocalDate.parse(ymd) }.getOrNull() ?: return ymd
        val today = LocalDate.now()
        return when (d) {
            today -> "Today"
            today.minusDays(1) -> "Yesterday"
            else -> d.format(DateTimeFormatter.ofPattern("EEE, MMM d", Locale.getDefault()))
        }
    }

    fun shortDate(ymd: String): String =
        runCatching { LocalDate.parse(ymd).format(DateTimeFormatter.ofPattern("MMM d", Locale.getDefault())) }.getOrDefault(ymd)

    fun ago(unix: Long): String {
        if (unix <= 0) return "never"
        val s = System.currentTimeMillis() / 1000 - unix
        return when {
            s < 90 -> "just now"
            s < 3600 -> "${s / 60} min ago"
            s < 86_400 -> "${s / 3600} h ago"
            else -> "${s / 86_400} d ago"
        }
    }

    fun int(v: Double?, suffix: String = ""): String = if (v == null) "—" else "${v.roundToInt()}$suffix"

    fun one(v: Double?, suffix: String = ""): String = if (v == null) "—" else String.format(Locale.getDefault(), "%.1f%s", v, suffix)

    fun steps(v: Double?): String = if (v == null) "—" else String.format(Locale.getDefault(), "%,d", v.roundToInt())

    /** A temperature DIFFERENCE in the user's units. */
    fun tempDelta(c: Double?): String {
        if (c == null) return "—"
        val v = if (imperial) c * 1.8 else c
        val sign = if (v > 0.05) "+" else if (v < -0.05) "−" else "±"
        return String.format(Locale.getDefault(), "%s%.1f %s", sign, abs(v), if (imperial) "°F" else "°C")
    }

    fun temp(c: Double?): String {
        if (c == null) return "—"
        return if (imperial) String.format(Locale.getDefault(), "%.1f °F", c * 1.8 + 32) else String.format(Locale.getDefault(), "%.1f °C", c)
    }

    fun distance(m: Double?): String {
        if (m == null) return "—"
        return if (imperial) String.format(Locale.getDefault(), "%.1f mi", m / 1609.344) else String.format(Locale.getDefault(), "%.1f km", m / 1000)
    }

    fun weight(kg: Double): String =
        if (imperial) "${(kg * 2.20462).roundToInt()} lb" else "${kg.roundToInt()} kg"

    fun height(m: Double): String =
        if (imperial) {
            val inches = (m / 0.0254).roundToInt()
            "${inches / 12}′ ${inches % 12}″"
        } else "${(m * 100).roundToInt()} cm"

    /** Render a contributor's value in its canonical unit. */
    fun contributor(value: Double?, unit: String): String = when (unit) {
        "bpm" -> int(value, " bpm")
        "ms" -> int(value, " ms")
        "c_delta" -> tempDelta(value)
        "min" -> dur(value)
        "pct" -> int(value, "%")
        "h" -> one(value, " h")
        "kcal" -> int(value, " cal")
        "count" -> int(value)
        "score" -> int(value)
        "share" -> if (value == null) "—" else "${(value * 100).roundToInt()}% of days"
        "days7" -> if (value == null) "—" else "${value.roundToInt()} of 7 days"
        "ratio" -> if (value == null) "—" else "${(value * 100).roundToInt()}% of usual"
        "met_min" -> int(value, " MET-min")
        "per_h" -> one(value, " an hour")
        "hour" -> hourOfDay(value?.let { if (it < 0) it + 24 else it })
        else -> one(value)
    }
}
