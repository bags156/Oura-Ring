package io.github.bags156.oura.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.bags156.oura.data.Repository
import io.github.bags156.oura.data.arr
import io.github.bags156.oura.data.bool
import io.github.bags156.oura.data.int
import io.github.bags156.oura.data.num
import io.github.bags156.oura.data.obj
import io.github.bags156.oura.data.objects
import io.github.bags156.oura.data.str
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt
import org.json.JSONObject

/**
 * Shadow mode: what this app would calculate if the ring were paired with it instead of the
 * Oura app, run on the same measurements Oura uploaded, next to Oura's own numbers.
 */
@Composable
fun CompareScreen(nav: Nav) {
    var result by remember { mutableStateOf<JSONObject?>(null) }
    var direct by remember { mutableStateOf<JSONObject?>(null) }
    LaunchedEffect(Unit) {
        result = Repository.compareJson()
        direct = Repository.directModeStatus()
    }
    val r = result

    DetailScaffold("This app vs Oura", onBack = { nav.pop() }) {
        item {
            Note(
                "If the ring were paired with this app instead of the Oura app, the app would work out every score " +
                    "itself. Here it runs that same math on the measurements Oura uploaded, so you can see how close it " +
                    "gets. Everywhere else, the numbers you see are still Oura's.",
                Modifier.padding(vertical = 8.dp),
            )
        }
        when {
            r == null -> item {
                Card {
                    Text("Comparing…", style = MaterialTheme.typography.titleSmall)
                    Spacer(Modifier.height(8.dp))
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
            !r.bool("available") -> item { Note("Nothing to compare yet. Sync with your Oura account first.") }
            else -> {
                val days = r.int("days_compared") ?: 0
                item { SectionTitle("Scores, last $days days") }
                r.arr("scores").objects().forEach { s -> item { ScoreGap(s, days, r.int("tuning_needs") ?: 10) } }
                item { SectionTitle("Steps and sleep stages") }
                item { StepsGap(r.obj("steps")) }
                item { StagesGap(r.obj("stages")) }
                val contributors = r.arr("contributors").objects()
                if (contributors.isNotEmpty()) {
                    item { SectionTitle("Where they differ most") }
                    item {
                        Card {
                            Note("Average gap between this app's part-score and Oura's, out of 100.")
                            contributors.forEach { c ->
                                KeyValue(
                                    "${c.str("label")} · ${scoreName(c.str("score"))}",
                                    "${Fmt.int(c.num("mean_gap"))} apart",
                                )
                            }
                        }
                    }
                }
                direct?.let { st -> item { SectionTitle("Direct ring mode") }; item { DirectModeCard(st) } }
                item { SectionTitle("Day by day") }
                item { DayTable(r.arr("days").objects()) }
            }
        }
    }
}

private fun scoreName(key: String?) = when (key) {
    "readiness" -> "Readiness"
    "sleep" -> "Sleep"
    "activity" -> "Activity"
    else -> key.orEmpty()
}

private fun scoreColor(key: String?) = when (key) {
    "readiness" -> Palette.Readiness
    "sleep" -> Palette.Sleep
    "activity" -> Palette.Activity
    else -> Palette.Text
}

@Composable
private fun ScoreGap(s: JSONObject, days: Int, tuningNeeds: Int) {
    val name = scoreName(s.str("score"))
    val gap = s.num("mean_gap")
    val bias = s.num("bias") ?: 0.0
    val tuned = s.num("tuned_mean_gap")
    val tunedBase = s.num("tuned_builtin_gap") ?: gap
    Card {
        Text(name, style = MaterialTheme.typography.titleSmall, color = scoreColor(s.str("score")))
        Text(
            if (gap == null) "Not enough days with both scores yet" else "Usually ${Fmt.one(gap)} points from Oura",
            style = MaterialTheme.typography.headlineSmall,
        )
        if (gap != null) {
            KeyValue("Within 5 points", "${Fmt.int(s.num("within5"))}% of days")
            KeyValue(
                "On average this app reads",
                when {
                    abs(bias) < 1.0 -> "about the same"
                    bias > 0 -> "${Fmt.one(bias)} higher"
                    else -> "${Fmt.one(-bias)} lower"
                },
            )
            KeyValue("Biggest miss", "${Fmt.int(s.num("largest"))} points")
            KeyValue(
                "Tuned to your history",
                when {
                    tuned == null -> "after $tuningNeeds days"
                    tunedBase != null && tuned < tunedBase - 0.5 -> "${Fmt.one(tuned)} points"
                    else -> "no better yet (more days needed)"
                },
            )
            if (tuned != null) {
                KeyValue("Tuned, within 5 points", "${Fmt.int(s.num("tuned_within5"))}% of days")
                Note(
                    "Checked on days it didn't learn from" +
                        (if (s.str("score") == "activity") ", after your first week (Oura was still using new-member defaults)." else "."),
                )
            }
        }
    }
}

@Composable
private fun StepsGap(st: JSONObject?) {
    val gap = st.num("median_gap_pct")
    val bias = st.num("bias_pct") ?: 0.0
    Card {
        Text("Steps", style = MaterialTheme.typography.titleSmall, color = Palette.Activity)
        if (gap == null) {
            Note("Not enough full days with steps yet.")
        } else {
            Text("Usually ${Fmt.int(gap)}% from Oura", style = MaterialTheme.typography.headlineSmall)
            KeyValue("This app's estimate runs", if (abs(bias) < 3) "about right" else if (bias > 0) "${Fmt.int(bias)}% high" else "${Fmt.int(-bias)}% low")
            KeyValue("Tuned to your history", st.num("tuned_median_gap_pct")?.let { "${Fmt.int(it)}%" } ?: "needs more days")
            Note("Oura counts steps with its own model, which this app can't use; it estimates them from how much you move each minute.")
        }
    }
}

@Composable
private fun StagesGap(st: JSONObject?) {
    Card {
        Text("Sleep stages", style = MaterialTheme.typography.titleSmall, color = Palette.Sleep)
        if (st.bool("available")) {
            Text("Matches Oura ${Fmt.int(st.num("agreement"))}% of the night", style = MaterialTheme.typography.headlineSmall)
            KeyValue("Guessing from the time of night alone", "${Fmt.int(st.num("baseline"))}%")
            KeyValue("Deep sleep off by", "${Fmt.int(st.num("deep_gap_min"))} min a night")
            KeyValue("REM off by", "${Fmt.int(st.num("rem_gap_min"))} min a night")
            Note("Tested on your ${st.int("nights_test") ?: 0} newest nights, which the model never saw.")
        } else {
            val have = st.int("nights") ?: 0
            val need = st.int("needed") ?: 20
            Text("After $need nights", style = MaterialTheme.typography.headlineSmall)
            Note("The app learns your sleep stages from Oura's and tests itself on nights it didn't learn from. You have $have of $need.")
        }
    }
}

private val dayFormat = DateTimeFormatter.ofPattern("EEE d", Locale.getDefault())

@Composable
private fun DayTable(days: List<JSONObject>) {
    Card {
        Note("Top: this app. Below: Oura.")
        Spacer(Modifier.height(6.dp))
        Row(Modifier.fillMaxWidth()) {
            Cell("", Palette.TextDim, Modifier.weight(1.1f), TextAlign.Start)
            listOf("Ready", "Sleep", "Activity", "Steps").forEach { Cell(it, Palette.TextDim, Modifier.weight(1f)) }
        }
        days.forEach { d ->
            Spacer(Modifier.height(8.dp))
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                val label = runCatching { LocalDate.parse(d.str("day")).format(dayFormat) }.getOrDefault(d.str("day").orEmpty())
                Cell(if (d.bool("today")) "Today" else label, Palette.Text, Modifier.weight(1.1f), TextAlign.Start)
                listOf("readiness", "sleep", "activity").forEach { k ->
                    val o = d.obj(k)
                    PairCell(o.num("app"), o.num("oura"), Modifier.weight(1f))
                }
                PairCell(d.obj("steps").num("app"), d.obj("steps").num("oura"), Modifier.weight(1f), steps = true)
            }
        }
    }
}

@Composable
private fun Cell(text: String, color: Color, modifier: Modifier, align: TextAlign = TextAlign.Center) {
    Text(text, style = MaterialTheme.typography.labelMedium, color = color, textAlign = align, modifier = modifier)
}

@Composable
private fun PairCell(app: Double?, oura: Double?, modifier: Modifier, steps: Boolean = false) {
    fun fmt(v: Double?) = when {
        v == null -> "—"
        steps && v >= 10_000 -> "${(v / 1000).roundToInt()}k"
        steps && v >= 1000 -> String.format(Locale.getDefault(), "%.1fk", v / 1000)
        else -> v.roundToInt().toString()
    }
    Column(modifier, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(1.dp)) {
        Text(fmt(app), style = MaterialTheme.typography.bodyMedium, color = Palette.Text)
        Text(fmt(oura), style = MaterialTheme.typography.labelSmall, color = Palette.TextDim)
    }
}

/** What direct ring mode has learned so far from your Oura account, so it starts tuned to you. */
@Composable
private fun DirectModeCard(st: JSONObject) {
    val cal = st.obj("calibration")
    val days = cal.int("days") ?: 0
    val parts = cal.arr("contributors").objects()
    val used = parts.count { it.bool("used") }
    Card {
        if (days == 0) {
            Text("Not tuned yet", style = MaterialTheme.typography.titleSmall)
            Note("After your next sync, the app copies what your Oura account shows into direct ring mode and keeps learning from every sync.")
            return@Card
        }
        Text("Tuned to $days days of your Oura history", style = MaterialTheme.typography.titleSmall)
        Note("If you switch to pairing the ring with this app, it starts with this. It learns again after every sync, and a learned piece is used only when it beats the built-in math on days it didn't learn from.")
        KeyValue("Score parts using your curves", "$used of ${parts.size}")
        KeyValue("Steps", if (cal.obj("steps").bool("used")) "your own curve" else "built-in curve for now")
        KeyValue(
            "Sleep stages",
            if (st.bool("staging_used")) "your own model (${Fmt.int(st.obj("staging").num("accuracy")?.times(100))}% match)"
            else "Oura-style model after 20 nights",
        )
    }
}
