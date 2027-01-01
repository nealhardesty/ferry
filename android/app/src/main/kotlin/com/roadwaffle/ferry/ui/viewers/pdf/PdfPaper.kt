package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.activity.compose.LocalActivity
import androidx.annotation.StringRes
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.FerryTheme

/** What the pages of every document are printed on (SPEC §22.10). */
internal enum class ReadingPaper(
    /** As the core keeps it, and as an iPhone writes it. */
    val key: String,
    @StringRes val words: Int,
    /** What white paper becomes. */
    val color: Color,
    /** What black print becomes. */
    val ink: Color,
) {
    /** As the document has it. */
    WHITE("white", R.string.paper_white, Color.White, Color(0xFF141414)),
    SEPIA("sepia", R.string.paper_sepia, Color(0.965f, 0.925f, 0.835f), Color(0xFF141414)),
    GRAY("gray", R.string.paper_gray, Color(0.18f, 0.18f, 0.18f), Color(0xFFE6E6E6)),
    BLACK("black", R.string.paper_black, Color.Black, Color(0xFFE6E6E6)),

    /** White, and black where the system is dark. */
    AUTO("auto", R.string.paper_auto, Color.White, Color(0xFF141414)),
    ;

    fun shown(systemIsDark: Boolean) =
        if (this != AUTO) {
            this
        } else if (systemIsDark) {
            BLACK
        } else {
            WHITE
        }

    /** Light words on it. */
    val isDark get() = this == GRAY || this == BLACK

    /** Whether the bars on it are dark; `null`: as the system is. */
    val bars: Boolean?
        get() =
            when (this) {
                SEPIA -> false
                GRAY, BLACK -> true
                WHITE, AUTO -> null
            }

    /** The room beside the pages; `null`: the theme's own. Round a black page no edge may show in a dark room. */
    val ground: Color?
        get() =
            when (this) {
                SEPIA -> Color(0.92f, 0.87f, 0.76f)
                GRAY -> Color(0xFF1C1C1E)
                BLACK -> Color.Black
                WHITE, AUTO -> null
            }

    /** How each color of the page is changed, as a matrix of [ColorMatrix]; `null`: not at all. */
    val matrix: FloatArray? =
        when (key) {
            // Everything times the color of the paper.
            "sepia" -> shades(0.965f to 0f, 0.925f to 0f, 0.835f to 0f)

            // Every color its opposite.
            "black" -> shades(-1f to WHOLE, -1f to WHOLE, -1f to WHOLE)

            // The same, laid on the gray: what was white is 18 %, and what was black stays white (screen).
            "gray" -> (GRAY_IS - 1).let { shades(it to WHOLE, it to WHOLE, it to WHOLE) }

            else -> null
        }

    val filter: ColorFilter? = matrix?.let { ColorFilter.colorMatrix(ColorMatrix(it)) }

    companion object {
        /** White for a value that this Ferry does not know. */
        fun of(key: String?) = entries.firstOrNull { it.key == key } ?: WHITE
    }
}

private const val WHOLE = 255f
private const val GRAY_IS = 0.18f

private fun shades(
    red: Pair<Float, Float>,
    green: Pair<Float, Float>,
    blue: Pair<Float, Float>,
) = floatArrayOf(
    *floatArrayOf(red.first, 0f, 0f, 0f, red.second),
    *floatArrayOf(0f, green.first, 0f, 0f, green.second),
    *floatArrayOf(0f, 0f, blue.first, 0f, blue.second),
    *floatArrayOf(0f, 0f, 0f, 1f, 0f),
)

/** Which pictures of a page keep their colors on dark paper. */
internal object Pictures {
    /** More of the page than this, and it is a scan: the picture is the page, and is turned dark with the rest. */
    private const val SCANNED = 0.55f

    /** More than this are a drawing, or a page cut in strips. */
    private const val MOST = 40

    /** Smaller than this, in points, it is a letter or an ornament. */
    private const val LEAST = 24f

    fun kept(
        found: List<Rect>,
        page: Size,
    ): List<Rect> {
        val whole = Rect(0f, 0f, page.width, page.height)
        val area = page.width * page.height
        val seen = found.filter { it.width > 0 && it.height > 0 && it.overlaps(whole) }.map(whole::intersect)
        if (area <= 0 || seen.sumOf { (it.width * it.height).toDouble() } > area * SCANNED) return emptyList()
        val large = seen.filter { it.width >= LEAST && it.height >= LEAST }
        return if (large.size > MOST) emptyList() else large
    }
}

/**
 * What stands round a document is light or dark with its paper, whatever the system is: a white bar or sheet over
 * black paper would blind. Without a document all is as the system is.
 */
@Composable
internal fun OnPaper(
    reader: PdfReader?,
    /** The document has the window to itself, and the system's own symbols at the top are over its bar. */
    isAlone: Boolean = false,
    content: @Composable () -> Unit,
) {
    val system = isSystemInDarkTheme()
    val dark = reader?.paper?.bars ?: system
    val window = LocalActivity.current?.window
    val view = LocalView.current
    if (isAlone && window != null && dark != system) {
        DisposableEffect(window, dark) {
            val bars = WindowCompat.getInsetsController(window, view)
            bars.isAppearanceLightStatusBars = !dark
            bars.isAppearanceLightNavigationBars = !dark
            onDispose {
                bars.isAppearanceLightStatusBars = !system
                bars.isAppearanceLightNavigationBars = !system
            }
        }
    }
    FerryTheme(dark, content)
}

/** What lies beside the pages, and under the bars. */
internal val PdfReader.ground: Color
    @Composable get() = paper.ground ?: MaterialTheme.colorScheme.surfaceContainer
