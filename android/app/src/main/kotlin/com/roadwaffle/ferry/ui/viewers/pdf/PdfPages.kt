package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import uniffi.ferry_ffi.ReadingLayout
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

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
