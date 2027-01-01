package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import kotlin.math.abs

/**
 * Lines to paragraphs, by the rules of SPEC §22.10: a line goes on where the one before it ended if it follows closely,
 * is as tall, and the one before was full or ended in the midst of a sentence.
 */
internal object Paragraphs {
    fun of(
        all: List<Line>,
        page: Size,
    ): List<Block> {
        val lines = all.filterNot { isPageNumber(it, page) }
        if (lines.isEmpty()) return emptyList()
        val usual = middle(lines.filterNot { it.stands }.ifEmpty { lines }.map { it.box.height }).coerceAtLeast(1f)
        val made = mutableListOf<Block>()
        val text = StringBuilder()
        val at = mutableListOf<Int>()
        var isHeading = false
        var before: Line? = null

        fun close() {
            if (text.isNotBlank()) made += Block(isHeading, text.toString(), at.toIntArray())
            text.clear()
            at.clear()
        }
        for (line in lines) {
            val isTall = !line.stands && line.box.height > usual * TALLER && line.text.length < LONGEST_HEADING
            val last = before
            if (last != null && isTall == isHeading && goesOn(last, line, lines, usual)) {
                if (isParted(text, line.text)) {
                    text.deleteAt(text.lastIndex)
                    at.removeAt(at.lastIndex)
                } else if (!isWrittenTogether(text.last(), line.text.first())) {
                    text.append(' ')
                    at += -1
                }
            } else {
                close()
                isHeading = isTall
            }
            text.append(line.text)
            at += line.start until line.end
            before = line
        }
        close()
        return made
    }

    /** A word that was parted at the end of the line. */
    private fun isParted(
        text: CharSequence,
        next: String,
    ) = text.length > 1 && text.last() in HYPHENS && text[text.length - 2].isLetter() && next.first().isLowerCase()

    private fun goesOn(
        before: Line,
        line: Line,
        among: List<Line>,
        usual: Float,
    ): Boolean {
        if (before.stands || line.stands || line.text.first() in BULLETS) return false
        val gap = line.box.top - before.box.bottom
        // Beside it or above it: another column, or another part.
        if (gap <= -usual * 0.6f || gap >= usual * 0.75f) return false
        if (abs(before.box.height - line.box.height) >= usual * 0.35f) return false
        // The lines that stand over each other are one column.
        val column = among.filter { !it.stands && it.box.left < before.box.right && it.box.right > before.box.left }
        val width = column.maxOf { it.box.right } - column.minOf { it.box.left }
        val isFull = before.box.width > width * FULL
        // Set in: a paragraph begins.
        val isSetIn =
            if (line.isRightToLeft) {
                before.box.right - line.box.right > usual * 0.7f && line.box.left < before.box.left + usual
            } else {
                line.box.left - before.box.left > usual * 0.7f && line.box.right > before.box.right - usual
            }
        return (isFull || isMidSentence(before.text, line.text)) && !isSetIn
    }

    /** A short line that ends in a comma, with a small letter after it: its writer broke it there. */
    private fun isMidSentence(
        one: String,
        two: String,
    ) = one.last() == ',' && two.first().isLowerCase()

    /** The number at the head or the foot is the page's, not the text's. */
    private fun isPageNumber(
        line: Line,
        page: Size,
    ): Boolean {
        val at = line.box.center.y
        val isAtEdge = at < page.height * EDGE || at > page.height * (1 - EDGE)
        return isAtEdge && line.text.length <= 5 && line.text.all(Char::isDigit)
    }

    /** The column a point is in: the lines that stand over each other there, as far apart as in any text. */
    fun column(
        at: Offset,
        lines: List<Line>,
    ): Rect? {
        val first =
            lines.firstOrNull {
                val touched =
                    Rect(
                        it.box.left - 4,
                        it.box.top - it.box.height / 2,
                        it.box.right + 4,
                        it.box.bottom + it.box.height / 2,
                    )
                !it.stands && touched.contains(at) && it.text.length > 8
            } ?: return null
        var box = first.box
        val rest = lines.filterTo(mutableListOf()) { it !== first && !it.stands }
        do {
            val grew =
                rest.removeAll { line ->
                    val near = maxOf(line.box.top - box.bottom, box.top - line.box.bottom) < line.box.height * 1.2f
                    val common = minOf(line.box.right, box.right) - maxOf(line.box.left, box.left)
                    // One that goes over two columns, a heading, is not of them.
                    val alike = line.box.width < box.width * 1.35f || box.width < line.box.height * 12
                    (near && common > 0 && alike).also { if (it) box = box.with(line.box) }
                }
        } while (grew)
        return box
    }

    private const val TALLER = 1.25f
    private const val LONGEST_HEADING = 120
    private const val FULL = 0.72f
    private const val EDGE = 0.1f
    private const val HYPHENS = "-\u2010"
    private const val BULLETS = "•◦▪‣●○■"
}
