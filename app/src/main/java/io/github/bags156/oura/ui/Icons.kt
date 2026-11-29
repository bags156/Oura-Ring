package io.github.bags156.oura.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

/** A handful of line icons (no icon library needed). */
object AppIcons {
    private fun line(vararg paths: String, fill: Boolean = false): ImageVector {
        val b = ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        for (p in paths) {
            b.addPath(
                pathData = PathParser().parsePathString(p).toNodes(),
                fill = if (fill) SolidColor(Color.White) else null,
                stroke = if (fill) null else SolidColor(Color.White),
                strokeLineWidth = 1.8f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }
        return b.build()
    }

    val Today = line("M4,11 L12,4 L20,11", "M6,10 L6,20 L18,20 L18,10")
    val Sleep = line("M19,14.5 A8,8 0 1,1 9.5,5 A6.5,6.5 0 0,0 19,14.5 Z")
    val Activity = line("M12,3 C14,7 18,9 18,14 A6,6 0 0,1 6,14 C6,11 8,9 9,7 C10,9 11,10 12,10 C12,8 11.5,5.5 12,3 Z")
    val Health = line("M3,12 L7,12 L9,7 L13,17 L15,12 L21,12")
    val Ring = line("M12,4 A8,8 0 1,1 11.99,4 Z", "M12,7.5 A4.5,4.5 0 1,1 11.99,7.5 Z")
    val Heart = line("M12,20 C5,15 3,11.5 3,8.5 A4.5,4.5 0 0,1 12,6.5 A4.5,4.5 0 0,1 21,8.5 C21,11.5 19,15 12,20 Z")
    val Back = line("M15,5 L8,12 L15,19")
    val Forward = line("M9,5 L16,12 L9,19")
    val Refresh = line("M20,11 A8,8 0 1,0 18,17", "M20,5 L20,11 L14,11")
    val Add = line("M12,5 L12,19", "M5,12 L19,12")
    val Close = line("M6,6 L18,18", "M18,6 L6,18")
    val Play = line("M8,5 L19,12 L8,19 Z", fill = true)
    val Stop = line("M7,7 L17,7 L17,17 L7,17 Z", fill = true)
    val Settings = line("M12,9 A3,3 0 1,1 11.99,9 Z", "M12,2.5 L12,5", "M12,19 L12,21.5", "M2.5,12 L5,12", "M19,12 L21.5,12", "M5.3,5.3 L7,7", "M17,17 L18.7,18.7", "M5.3,18.7 L7,17", "M17,7 L18.7,5.3")
    val Battery = line("M3,8 L18,8 L18,16 L3,16 Z", "M20,10.5 L20,13.5")
    val Search = line("M10.5,4 A6.5,6.5 0 1,1 10.49,4 Z", "M15.5,15.5 L20,20")
    val Tag = line("M3,12 L12,3 L20,3 L20,11 L11,20 Z", "M16,7 L16.01,7")
    val Info = line("M12,3 A9,9 0 1,1 11.99,3 Z", "M12,11 L12,16", "M12,8 L12.01,8")
    val Check = line("M5,12.5 L10,17 L19,7")
    val Calendar = line("M4,6 L20,6 L20,20 L4,20 Z", "M4,10 L20,10", "M8,3.5 L8,7.5", "M16,3.5 L16,7.5")
    val Moon = Sleep
    val Bolt = line("M13,3 L5,14 L12,14 L11,21 L19,10 L12,10 Z")
    val Thermometer = line("M10,4 A2,2 0 0,1 14,4 L14,14 A4,4 0 1,1 10,14 Z")
    val Lungs = line("M12,4 L12,12", "M12,12 C9,10 5,11 5,16 C5,19 7,20 9,19 C11,18 11,15 12,12", "M12,12 C15,10 19,11 19,16 C19,19 17,20 15,19 C13,18 13,15 12,12")
}
