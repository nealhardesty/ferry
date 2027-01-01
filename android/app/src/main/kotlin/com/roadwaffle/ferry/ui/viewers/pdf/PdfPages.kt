package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import com.roadwaffle.ferry.ui.viewers.pdf.file.Chapter
import uniffi.ferry_ffi.ReadingLayout
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** Which pages stand side by side, and which come after them (SPEC §22.10). Pages and spreads count from 0. */
internal data class Spreads(
    val count: Int,
    val layout: ReadingLayout,
    /** Two stand side by side: chosen, and there is room. */
    val two: Boolean,
) {
    private val titleAlone = layout == ReadingLayout.DOUBLE_TITLE

    val size: Int
        get() =
            when {
                !two -> count
                titleAlone -> 1 + count / 2
                else -> (count + 1) / 2
            }

    fun of(page: Int): Int =
        when {
            !two -> page
            titleAlone -> (page + 1) / 2
            else -> page / 2
        }

    fun pages(spread: Int): List<Int> {
        val first =
            when {
                !two -> return listOf(spread)
                titleAlone && spread == 0 -> return listOf(0)
                titleAlone -> spread * 2 - 1
                else -> spread * 2
            }
        return listOf(first, first + 1).filter { it < count }
    }
}

internal val ReadingLayout.isTwo get() = this == ReadingLayout.DOUBLE || this == ReadingLayout.DOUBLE_TITLE

/** Whether two pages are large enough side by side, all in dp. */
internal fun roomForTwo(
    page: Size,
    room: Size,
): Boolean {
    if (page.width <= 0 || page.height <= 0) return false
    val one = min(room.width / page.width, room.height / page.height)
    val two = min(room.width / (2 * page.width), room.height / page.height)
    return two * page.width >= LEAST_WIDTH || two >= ENOUGH * one
}

private const val LEAST_WIDTH = 320f
private const val ENOUGH = 0.75f

/** What a tap at [x] of [width], both in dp, turns: 1 on, -1 back, 0 nothing. The next page lies where it comes from. */
internal fun edgeTurn(
    x: Float,
    width: Float,
    rightToLeft: Boolean,
): Int {
    val edge = min(width / EDGE, WIDEST_EDGE)
    val side =
        if (x <= edge) {
            -1
        } else if (x >= width - edge) {
            1
        } else {
            0
        }
    return if (rightToLeft) -side else side
}

private const val EDGE = 5f
private const val WIDEST_EDGE = 110f

/** Where a page lies on a line through the book, from 0 to 1. Pages from right to left are gone through that way. */
internal fun partOf(
    page: Int,
    count: Int,
    turned: Boolean,
): Float {
    if (count <= 1) return 0f
    val part = page.coerceIn(0, count - 1).toFloat() / (count - 1)
    return if (turned) 1 - part else part
}

internal fun pageAt(
    part: Float,
    count: Int,
    turned: Boolean,
): Int = ((if (turned) 1 - part else part).coerceIn(0f, 1f) * max(count - 1, 0)).roundToInt()

/** Where the chapters begin on that line; none when they would be a fence. */
internal fun strokes(chapters: List<Chapter>): List<Int> =
    chapters
        .filter { it.level == 0 && it.page > 0 }
        .map { it.page }
        .distinct()
        .takeIf { it.size <= MOST_STROKES }
        .orEmpty()

private const val MOST_STROKES = 40

/** The last page before the next chapter begins. */
internal fun chapterEnd(
    chapters: List<Chapter>,
    page: Int,
    count: Int,
): Int = (chapters.firstOrNull { it.page > page }?.page ?: count) - 1

/** Never none: who is not done has some of it left. */
internal fun minutes(
    pages: Int,
    each: Long,
): Int = (max(pages, 0) * each.toDouble() / MINUTE_MS).roundToInt().coerceAtLeast(1)

private const val MINUTE_MS = 60_000

/** How far a document is, in percent. Never 100: it would be finished. */
internal fun percent(
    page: Int,
    pages: Int,
): Int = ((page + 1) * 100.0 / max(pages, 1)).roundToInt().coerceIn(1, 99)

/** Which part of a page is shown when the empty margins are cut off. Never into anything. */
internal object Trim {
    /** What is left round the text, in points. */
    private const val RIM = 10f
    private const val UNLIKE = 24
    private const val SLIVER = 0.2f

    /** The rectangle that holds every dot unlike the paper, whose shade is that of the corners. */
    fun filled(
        width: Int,
        height: Int,
        shade: (Int, Int) -> Int,
    ): Rect? {
        if (width <= 2 || height <= 2) return null
        val corners =
            listOf(shade(1, 1), shade(width - 2, 1), shade(1, height - 2), shade(width - 2, height - 2)).sorted()
        val paper = corners[2]
        var left = width
        var top = height
        var right = -1
        var bottom = -1
        for (y in 0 until height) {
            for (x in 0 until width) {
                if (abs(shade(x, y) - paper) <= UNLIKE) continue
                left = min(left, x)
                right = max(right, x)
                top = min(top, y)
                bottom = max(bottom, y)
            }
        }
        if (right < left) return null
        return Rect(left.toFloat(), top.toFloat(), right + 1f, bottom + 1f)
    }

    /** The usual box of some pages: the middle one of each edge. */
    fun usual(boxes: List<Rect>): Rect? {
        if (boxes.isEmpty()) return null

        fun middle(edge: (Rect) -> Float) = boxes.map(edge).sorted()[boxes.size / 2]
        return Rect(middle(Rect::left), middle(Rect::top), middle(Rect::right), middle(Rect::bottom))
    }

    fun box(
        page: Size,
        filled: Rect?,
        usual: Rect?,
    ): Rect {
        val whole = Rect(0f, 0f, page.width, page.height)
        val inner = filled ?: usual ?: return whole
        val all =
            if (usual == null) {
                inner
            } else {
                Rect(
                    min(inner.left, usual.left),
                    min(inner.top, usual.top),
                    max(inner.right, usual.right),
                    max(inner.bottom, usual.bottom),
                )
            }
        val shown = all.inflate(RIM).intersect(whole)
        // A sliver is no page: something is odd about it.
        return if (shown.width >= page.width * SLIVER && shown.height >= page.height * SLIVER) shown else whole
    }
}
