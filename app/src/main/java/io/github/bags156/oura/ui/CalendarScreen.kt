package io.github.bags156.oura.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.AppView
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale

/**
 * Every date with data — this app's ring data and your imported Oura history —
 * by month. Tap a day to open it on the Today / Sleep / Readiness / Activity screens.
 */
@Composable
fun CalendarScreen(nav: Nav, view: AppView?) {
    val entries = view?.calendar.orEmpty()
    val current = nav.day(view)?.ymd?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: LocalDate.now()
    val first = entries.keys.minOrNull()?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
    var month by remember { mutableStateOf(YearMonth.from(current)) }
    val today = LocalDate.now()
    DetailScaffold("Calendar", onBack = { nav.pop() }) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 8.dp)) {
                IconButton(onClick = { month = month.minusYears(1) }) { Text("«", color = Palette.TextDim) }
                IconButton(onClick = { month = month.minusMonths(1) }) { Icon(AppIcons.Back, "Previous month", tint = Palette.TextDim) }
                Text(
                    month.format(DateTimeFormatter.ofPattern("MMMM yyyy", Locale.getDefault())),
                    style = MaterialTheme.typography.titleLarge,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f),
                )
                IconButton(onClick = { month = month.plusMonths(1) }, enabled = month < YearMonth.from(today)) {
                    Icon(AppIcons.Forward, "Next month", tint = Palette.TextDim)
                }
                IconButton(onClick = { month = minOf(month.plusYears(1), YearMonth.from(today)) }, enabled = month < YearMonth.from(today)) {
                    Text("»", color = Palette.TextDim)
                }
            }
        }
        item {
            val firstDow = DayOfWeek.MONDAY
            Row(Modifier.fillMaxWidth()) {
                for (i in 0 until 7) {
                    Text(
                        firstDow.plus(i.toLong()).getDisplayName(TextStyle.NARROW, Locale.getDefault()),
                        style = MaterialTheme.typography.labelSmall,
                        color = Palette.TextFaint,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
            Spacer(Modifier.height(4.dp))
            val start = month.atDay(1)
            val lead = (start.dayOfWeek.value - firstDow.value + 7) % 7
            val cells = lead + month.lengthOfMonth()
            val rows = (cells + 6) / 7
            for (r in 0 until rows) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (c in 0 until 7) {
                        val idx = r * 7 + c - lead
                        Box(Modifier.weight(1f).aspectRatio(0.85f).padding(vertical = 2.dp)) {
                            if (idx in 0 until month.lengthOfMonth()) {
                                val date = month.atDay(idx + 1)
                                DayCell(date, entries[date.toString()], date == current, date == today, !date.isAfter(today)) {
                                    nav.openDate(date.toString(), view)
                                    nav.tab = Tab.Today
                                    nav.pop()
                                }
                            }
                        }
                    }
                }
            }
        }
        item {
            Spacer(Modifier.height(12.dp))
            Legend("Readiness 85+" to Palette.Good, "70–84" to Palette.Text, "below 70" to Palette.Warn)
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 6.dp)) {
                Box(Modifier.size(10.dp).clip(CircleShape).border(1.5.dp, Palette.TextDim, CircleShape))
                Text("  Ring outline = from your Oura history", style = MaterialTheme.typography.bodySmall, color = Palette.TextDim)
            }
            val ring = entries.count { !it.value.third }
            val oura = entries.count { it.value.third }
            Note(
                buildString {
                    append("$ring days of ring data")
                    if (oura > 0) append(" · $oura days of Oura history")
                    first?.let { append(" · since ${it.format(DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.getDefault()))}") }
                    append(". Any date can be opened, even without a dot — older ring days are scored as of that day.")
                },
                Modifier.padding(top = 8.dp),
            )
        }
    }
}

@Composable
private fun DayCell(date: LocalDate, e: Triple<Double?, Double?, Boolean>?, selected: Boolean, isToday: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val score = (e?.first ?: e?.second)?.toInt()
    val color = if (e == null) Palette.TextFaint else Palette.scoreColor(score)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(if (selected) Palette.Readiness.copy(alpha = 0.18f) else androidx.compose.ui.graphics.Color.Transparent)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "${date.dayOfMonth}",
            style = MaterialTheme.typography.bodyMedium,
            color = when {
                !enabled -> Palette.TextFaint.copy(alpha = 0.4f)
                isToday -> Palette.Readiness
                else -> Palette.Text
            },
        )
        Spacer(Modifier.height(4.dp))
        when {
            e == null -> Spacer(Modifier.size(8.dp))
            e.third -> Box(Modifier.size(8.dp).clip(CircleShape).border(1.5.dp, color, CircleShape))
            else -> Box(Modifier.size(8.dp).clip(CircleShape).background(color))
        }
        if (score != null) {
            Text("$score", style = MaterialTheme.typography.labelSmall, color = Palette.TextFaint)
        }
    }
}
