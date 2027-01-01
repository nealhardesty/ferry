package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import java.text.BreakIterator
import kotlin.math.abs

/** One printed line. [start] and [end] count in the page's text. */
internal class Line(
    val start: Int,
    val end: Int,
    val text: String,
    /** As high as its type and not as its letters, on the page as its words lie. */
    val box: Rect,
    val stands: Boolean = false,
    val isRightToLeft: Boolean = false,
)

/** A paragraph or a heading, which can be set in any size. */
internal class Block(
    val isHeading: Boolean,
    val text: String,
    /** Which letter of the page's text each letter is; -1 for a space that stood for the end of a line. */
    private val at: IntArray,
) {
    /** The parts of the page's text that a part of this one stands for. */
    fun onPage(range: IntRange): List<IntRange> {
        val made = mutableListOf<IntRange>()
        for (index in range) {
            val there = at.getOrNull(index)?.takeIf { it >= 0 } ?: continue
            val last = made.lastOrNull()
            if (last != null &&
                there == last.last + 1
            ) {
                made[made.lastIndex] = last.first..there
            } else {
                made += there..there
            }
        }
        return made
    }

    fun holds(onPage: IntRange): IntRange? {
        val first = at.indexOfFirst { it in onPage }
        return if (first < 0) null else first..at.indexOfLast { it in onPage }
    }
}

/** Something to say in one breath. */
internal data class Sentence(
    val page: Int,
    val block: Int,
    /** In the block's text. */
    val range: IntRange,
    val text: String,
)

/**
 * What a page says, put together again from its letters: lines in the order they are read, and paragraphs (SPEC §22.10).
 * Search, selecting, Show as Text and Read Aloud all count in [text].
 */
internal class PageText(
    private val page: Size,
    private val turn: Turn,
    /** Its lines, with a line feed between two. */
    val text: String,
    private val boxes: List<Rect?>,
    val lines: List<Line>,
) {
    val blocks: List<Block> = Paragraphs.of(lines, turn.size(page))
    val isEmpty get() = blocks.isEmpty()

    val isReadable get() = isReadable(text)

    /** Where a part of the text stands on the page as it is shown, line by line. */
    fun marks(range: IntRange): List<Rect> =
        lines.flatMap { line ->
            val made = mutableListOf<Rect>()
            val reach = line.box.height
            for (index in maxOf(range.first, line.start)..minOf(range.last, line.end - 1)) {
                val box = boxes[index] ?: continue
                val here = if (line.stands) box else Rect(box.left, line.box.top, box.right, line.box.bottom)
                val last = made.lastOrNull()
                if (last != null && here.left - last.right < reach && last.left - here.right < reach) {
                    made[made.lastIndex] = last.with(here)
                } else {
                    made += here
                }
            }
            made.map { turn.back(it, page) }
        }

    /** The lower corners of a part: where its first letter begins, and where its last one ends. */
    fun ends(range: IntRange): Pair<Offset, Offset>? {
        val first = range.firstOrNull { boxes[it] != null } ?: return null
        val last = range.last { boxes[it] != null }

        fun corner(
            index: Int,
            isStart: Boolean,
        ): Offset {
            val box = boxes[index]!!
            val line = lines.first { index < it.end }
            val at = if (text[index].isRightToLeft() == isStart) box.right else box.left
            return turn.back(Offset(at, if (line.stands) box.bottom else line.box.bottom), page)
        }
        return corner(first, true) to corner(last, false)
    }

    /** The word under a finger. Null where there is none. */
    fun wordAt(at: Offset): IntRange? {
        val laid = turn.lay(at, page)
        val line = lines.firstOrNull { it.box.inflate(TOUCH).contains(laid) } ?: return null
        val index =
            (line.start until line.end)
                .filter { boxes[it] != null }
                .minByOrNull { boxes[it]!!.awayFrom(laid) }
                ?.takeIf { boxes[it]!!.awayFrom(laid) < line.box.height } ?: return null
        val words = BreakIterator.getWordInstance()
        words.setText(line.text)
        val end = words.following(index - line.start)
        val range = line.start + words.previous()..line.start + end - 1
        return range.takeIf { text.substring(range).any(Char::isLetterOrDigit) } ?: index..index
    }

    /** The place between two letters that is nearest to a finger, which may be beside the text. */
    fun placeAt(at: Offset): Int? {
        val laid = turn.lay(at, page)
        val line =
            lines.minByOrNull { line ->
                val box = line.box
                val down = maxOf(box.top - laid.y, laid.y - box.bottom, 0f)
                val across = maxOf(box.left - laid.x, laid.x - box.right, 0f)
                down * down + across * across
            } ?: return null
        var found = line.start
        var least = Float.MAX_VALUE
        for (index in line.start until line.end) {
            val box = boxes[index] ?: continue
            val isLeft = text[index].isRightToLeft()
            val (start, end) = if (isLeft) box.right to box.left else box.left to box.right
            for ((edge, place) in listOf(start to index, end to index + 1)) {
                val far = if (line.stands) abs(box.center.y - laid.y) else abs(edge - laid.x)
                if (far < least) {
                    least = far
                    found = place
                }
            }
        }
        return found
    }

    /** What is copied of a part: paragraphs as paragraphs, and not in the lines they were printed in. */
    fun words(range: IntRange): String {
        val parts = blocks.mapNotNull { block -> block.holds(range)?.let(block.text::substring) }
        // The page's own number is in no paragraph.
        return if (parts.isEmpty()) text.substring(range) else parts.joinToString("\n")
    }

    /** The column a finger is in, on the page as it is shown. */
    fun columnAt(at: Offset): Rect? =
        if (turn != Turn.NONE) null else Paragraphs.column(at, lines)?.takeIf { it.width < page.width * NARROWER }

    fun sentences(
        number: Int,
        split: (String) -> List<IntRange> = ::sentencesOf,
    ): List<Sentence> =
        blocks.flatMapIndexed { index, block ->
            split(block.text).map { Sentence(number, index, it, block.text.substring(it)) }
        }

    companion object {
        private const val TOUCH = 4f
        private const val NARROWER = 0.86f

        fun of(letters: PageLetters): PageText {
            val turn = PageRows.turnOf(letters)
            val text = StringBuilder()
            val boxes = mutableListOf<Rect?>()
            val lines =
                PageRows.of(letters, turn).map { row ->
                    if (text.isNotEmpty()) {
                        text.append('\n')
                        boxes += null
                    }
                    val start = text.length
                    for (letter in row.letters) {
                        text.append(letter.char)
                        boxes += letter.box
                    }
                    val box =
                        if (row.stands) {
                            Rect(row.left, row.top, row.right, row.bottom)
                        } else {
                            Rect(row.left, row.base - row.type * ABOVE, row.right, row.base + row.type * BELOW)
                        }
                    Line(start, text.length, text.substring(start), box, row.stands, row.isRightToLeft)
                }
            return PageText(letters.size, turn, text.toString(), boxes, lines)
        }

        /** What a line of type has over and under the line it stands on, as shares of its size. */
        private const val ABOVE = 0.9f
        private const val BELOW = 0.25f
    }
}

/** A few letters may stand on a scan all the same: a stamp, or a number that the scanner put there. */
internal fun isReadable(text: String) = text.count(Char::isLetter) >= 6 || text.count { !it.isWhitespace() } >= 12

private fun Rect.awayFrom(at: Offset): Float {
    val across = maxOf(left - at.x, at.x - right, 0f)
    val down = maxOf(top - at.y, at.y - bottom, 0f)
    return across + down / 2
}

internal fun Rect.with(other: Rect) =
    Rect(minOf(left, other.left), minOf(top, other.top), maxOf(right, other.right), maxOf(bottom, other.bottom))
