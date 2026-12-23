package io.github.bags156.oura.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** Palette: deep night background, warm paper text, one accent per score. */
object Palette {
    val Bg = Color(0xFF0E1116)
    val Surface = Color(0xFF171B22)
    val SurfaceHi = Color(0xFF1F242D)
    val Line = Color(0xFF2A303B)
    val Text = Color(0xFFECE7DD)
    val TextDim = Color(0xFF9AA0AA)
    val TextFaint = Color(0xFF656B76)

    val Readiness = Color(0xFF7FC8B2)
    val Sleep = Color(0xFF8E9BFF)
    val Activity = Color(0xFFF2A65A)
    val Heart = Color(0xFFF07178)
    val Stress = Color(0xFFE5C07B)
    val Good = Color(0xFF8BD17C)
    val Warn = Color(0xFFE5C07B)
    val Bad = Color(0xFFEF6F6C)

    // sleep stages
    val Deep = Color(0xFF4F5BD5)
    val Light = Color(0xFF8E9BFF)
    val Rem = Color(0xFF5EC4E8)
    val Awake = Color(0xFFECE7DD)

    // stress states
    val Stressed = Color(0xFFE07A5F)
    val Engaged = Color(0xFFE5C07B)
    val Relaxed = Color(0xFF7FB8C8)
    val Restored = Color(0xFF7FC8B2)

    fun scoreColor(score: Int?): Color = when {
        score == null -> TextFaint
        score >= 85 -> Good
        score >= 70 -> Text
        score >= 60 -> Warn
        else -> Bad
    }
}

private val colors = darkColorScheme(
    primary = Palette.Readiness,
    onPrimary = Palette.Bg,
    secondary = Palette.Sleep,
    secondaryContainer = Color(0xFF26323A),
    onSecondaryContainer = Palette.Text,
    tertiary = Palette.Activity,
    background = Palette.Bg,
    onBackground = Palette.Text,
    surface = Palette.Bg,
    onSurface = Palette.Text,
    surfaceVariant = Palette.Surface,
    onSurfaceVariant = Palette.TextDim,
    surfaceContainer = Palette.Surface,
    surfaceContainerHigh = Palette.SurfaceHi,
    surfaceContainerHighest = Palette.SurfaceHi,
    surfaceContainerLow = Palette.Surface,
    outline = Palette.Line,
    outlineVariant = Palette.Line,
    error = Palette.Bad,
)

private val base = Typography()
private val type = Typography(
    displayLarge = base.displayLarge.copy(fontWeight = FontWeight.Light),
    displayMedium = base.displayMedium.copy(fontWeight = FontWeight.Light),
    headlineLarge = base.headlineLarge.copy(fontFamily = FontFamily.Serif),
    headlineMedium = base.headlineMedium.copy(fontFamily = FontFamily.Serif),
    headlineSmall = base.headlineSmall.copy(fontFamily = FontFamily.Serif),
    titleLarge = base.titleLarge.copy(fontFamily = FontFamily.Serif),
    labelSmall = TextStyle(fontSize = 11.sp, letterSpacing = 0.8.sp, fontWeight = FontWeight.Medium),
)

@Composable
fun RingTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = colors, typography = type, content = content)
}
