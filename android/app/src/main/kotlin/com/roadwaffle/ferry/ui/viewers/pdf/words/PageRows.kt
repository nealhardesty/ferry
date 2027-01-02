package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import java.text.Normalizer
import kotlin.math.abs

/** A letter as the renderer gave it, or a space that Ferry puts between two parts of a line. */
internal class Letter(
    val char: Char,
    val box: Rect?,
    val foot: Offset?,
)

/** One printed line while the page is being put together. */
internal class Row(
    val letters: List<Letter>,
) {
    val seen = letters.filter { it.box != null }
    private val first = seen.first().box!!
    private val last = seen.last().box!!
    val left = seen.minOf { it.box!!.left }
    val right = seen.maxOf { it.box!!.right }
    val top = seen.minOf { it.box!!.top }
    val bottom = seen.maxOf { it.box!!.bottom }

    /** Its letters stand one over the other. */
    val stands = abs(last.center.y - first.center.y) > maxOf(abs(last.center.x - first.center.x), first.height)
    val goesUp = last.center.y < first.center.y
    val isRightToLeft = runsLeft(seen)

    /** The line its letters stand on, and the size of its type. */
    val base = middle(seen.map { it.foot!!.y })
    val type by lazy { if (stands) right - left else size() }

    /**
     * The renderer's boxes are as high as the letters happen to be: "now" is lower than "They". So the size is told by
     * what each kind of letter has of it.
     */
    private fun size(): Float {
        fun of(
            share: Float,
            which: (Char) -> Boolean,
        ) = seen.filter { which(it.char) }.map { (it.foot!!.y - it.box!!.top - ROUNDED) / share }
        val sizes =
            of(TALL_SHARE) { it in TALL || it in '0'..'9' || (it.isUpperCase() && it.isPlain()) }
                .ifEmpty { of(SMALL_SHARE) { it in SMALL } }
                .ifEmpty { of(HEBREW_SHARE) { it in '\u05D0'..'\u05EA' && it != '\u05DC' } }
        if (sizes.isNotEmpty()) return middle(sizes).coerceAtLeast(1f)
        val high = bottom - top
        return (if (seen.any { it.char.isIdeographic() }) high / IDEOGRAPH_SHARE else high / WHOLE_SHARE).coerceAtLeast(
            1f,
        )
    }

    private companion object {
        const val ROUNDED = 0.3f
        const val TALL_SHARE = 0.72f
        const val SMALL_SHARE = 0.52f
        const val HEBREW_SHARE = 0.64f
        const val IDEOGRAPH_SHARE = 0.95f
        const val WHOLE_SHARE = 1.15f
        const val TALL = "bdfhkl"
        const val SMALL = "acemnorsuvwxzαγεικνοπστυωавгежзиклмнопстхчшыьэюя"
    }
}

private fun Char.isPlain() = Normalizer.isNormalized(toString(), Normalizer.Form.NFD)

internal fun Char.isIdeographic() =
    this in '\u3000'..'\u9FFF' || this in '\uF900'..'\uFAFF' || this in '\uFF00'..'\uFFEF' || this in '\uAC00'..'\uD7AF'

/** Chinese and Japanese have no space between two lines; Korean has. */
internal fun isWrittenTogether(
    one: Char,
    two: Char,
) = one.isIdeographic() && two.isIdeographic() && one !in HANGUL && two !in HANGUL

private val HANGUL = '\uAC00'..'\uD7AF'

internal fun Char.isRightToLeft() =
    Character.getDirectionality(this).let {
        it == Character.DIRECTIONALITY_RIGHT_TO_LEFT || it == Character.DIRECTIONALITY_RIGHT_TO_LEFT_ARABIC
    }

private fun runsLeft(letters: List<Letter>): Boolean {
    val left = letters.count { it.char.isRightToLeft() }
    return left > 0 && left >= letters.count { it.char.isLetter() } - left
}

internal fun middle(all: List<Float>) = all.sorted()[all.size / 2]

/** From the renderer's one text to the lines of a page in the order they are read. */
internal object PageRows {
    fun turnOf(page: PageLetters): Turn {
        val rows = split(page, Turn.NONE)
        val (standing, lying) = rows.partition { it.stands }
        if (standing.sumOf { it.seen.size } <= lying.sumOf { it.seen.size }) return Turn.NONE
        return if (standing.count { it.goesUp } * 2 > standing.size) Turn.UPWARDS else Turn.DOWNWARDS
    }

    fun of(
        page: PageLetters,
        turn: Turn,
    ): List<Row> {
        val rows = split(page, turn)
        // Of a page that is turned the renderer gives the last line first.
        val upside = rows.zipWithNext().count { (one, next) -> next.base < one.base }
        val ordered = if (turn != Turn.NONE && upside * 2 > rows.size - 1) rows.reversed() else rows
        return columns(whole(ordered))
    }

    private fun split(
        page: PageLetters,
        turn: Turn,
    ): List<Row> {
        val rows = mutableListOf<Row>()
        var letters = mutableListOf<Letter>()

        fun close() {
            while (letters.isNotEmpty() && letters.last().box == null) letters.removeAt(letters.lastIndex)
            if (letters.isNotEmpty()) rows += Row(letters)
            letters = mutableListOf()
        }
        page.text.forEachIndexed { index, char ->
            when {
                char == '\n' || char == '\r' -> {
                    close()
                }

                char.isWhitespace() -> {
                    if (letters.isNotEmpty() && letters.last().char != ' ') letters += SPACE
                }

                else -> {
                    val box = page.box(index)?.let { turn.lay(it, page.size) }
                    val foot = page.foot(index)?.let { turn.lay(it, page.size) }
                    if (box != null && foot != null) usual(char).mapTo(letters) { Letter(it, box, foot) }
                }
            }
        }
        close()
        return rows
    }

    /** Some letters come in a form that only a printer needs: 日 as a radical, an Arabic letter as it is joined. */
    private fun usual(char: Char): String =
        when (char) {
            in '\u2E80'..'\u2FDF', in '\uF900'..'\uFDFF', in '\uFE70'..'\uFEFC' -> {
                Normalizer.normalize(char.toString(), Normalizer.Form.NFKC).filterNot(Char::isWhitespace)
            }

            in '\u0000'..'\u001F', '\uFFFE', '\uFFFF', '\uFEFF', '\u200B' -> {
                ""
            }

            '\u00AD' -> {
                "-"
            }

            else -> {
                char.toString()
            }
        }

    /** An emoji on the page, and each letter comes as a line of its own, without the spaces: put together again. */
    private fun whole(rows: List<Row>): List<Row> {
        val made = mutableListOf<Row>()
        for (row in rows) {
            val before = made.lastOrNull()
            val gap = before?.let { between(it, row) }
            if (before == null || gap == null) {
                made += row
                continue
            }
            val space = if (gap > before.type * SPACE_LEAST) listOf(SPACE) else emptyList()
            made[made.lastIndex] = Row(before.letters + space + row.letters)
        }
        return made
    }

    /** How far apart two parts of one line are. Null when they are not of one line. */
    private fun between(
        one: Row,
        next: Row,
    ): Float? {
        if (one.stands || next.stands) return null
        val type = maxOf(one.type, next.type)
        if (abs(one.base - next.base) > type * 0.2f) return null
        val gap = if (one.isRightToLeft || next.isRightToLeft) one.left - next.right else next.left - one.right
        return gap.takeIf { it > -type * 0.2f && it < type }
    }

    /**
     * Where a document draws its columns line by line, the renderer gives a line of the left one and a line of the right
     * one as one. They are parted where the same gap goes down through several lines of prose; a table stays in its rows.
     */
    private fun columns(rows: List<Row>): List<Row> {
        val made = mutableListOf<Row>()
        var index = 0
        while (index < rows.size) {
            val gutter = gutter(rows, index)
            if (gutter == null) {
                made += rows[index++]
                continue
            }
            val part = rows.subList(index, gutter.end)
            val left = columns(part.mapNotNull { it.beside(gutter.at, isLeft = true) })
            val right = columns(part.mapNotNull { it.beside(gutter.at, isLeft = false) })
            made += if (part.count { it.isRightToLeft } * 2 > part.size) right + left else left + right
            index = gutter.end
        }
        return made
    }

    private class Gutter(
        val at: Float,
        val end: Int,
    )

    private fun Row.beside(
        at: Float,
        isLeft: Boolean,
    ): Row? {
        val mine = letters.filter { it.box == null || (it.box.center.x < at) == isLeft }
        val kept = mine.dropWhile { it.box == null }.dropLastWhile { it.box == null }
        return if (kept.isEmpty()) null else Row(kept)
    }

    private fun Row.gaps(): List<ClosedFloatingPointRange<Float>> {
        if (stands) return emptyList()
        val boxes = seen.map { it.box!! }.sortedBy { it.left }
        var edge = boxes.first().right
        val found = mutableListOf<ClosedFloatingPointRange<Float>>()
        for (box in boxes) {
            if (box.left - edge > type * GUTTER_LEAST) found += edge..box.left
            edge = maxOf(edge, box.right)
        }
        return found
    }

    private fun gutter(
        rows: List<Row>,
        from: Int,
    ): Gutter? = rows[from].gaps().firstNotNullOfOrNull { gutter(rows, from, it) }

    private fun gutter(
        rows: List<Row>,
        from: Int,
        gap: ClosedFloatingPointRange<Float>,
    ): Gutter? {
        val type = rows[from].type
        var left = gap.start
        var right = gap.endInclusive
        var end = from + 1
        val both = mutableListOf(rows[from])
        while (end < rows.size) {
            val row = rows[end]
            val down = row.base - rows[end - 1].base
            if (row.stands || down <= 0 || down > type * 3) break
            val same =
                row.gaps().firstOrNull { minOf(right, it.endInclusive) - maxOf(left, it.start) > type * GUTTER_LEAST }
            when {
                same != null -> {
                    left = maxOf(left, same.start)
                    right = minOf(right, same.endInclusive)
                    both += row
                }

                down > type * 1.7f -> {
                    break
                }

                right - row.right > type * GUTTER_LEAST -> {
                    left = maxOf(left, row.right)
                }

                row.left - left > type * GUTTER_LEAST -> {
                    right = minOf(right, row.left)
                }

                else -> {
                    break
                }
            }
            end++
        }
        if (both.size < 3) return null
        val at = (left + right) / 2

        fun isProse(isLeft: Boolean): Boolean {
            val parts = both.mapNotNull { it.beside(at, isLeft) }
            val widths = parts.map { it.right - it.left }
            return parts.sumOf { it.seen.size } >= both.size * 12 && middle(widths) > widths.max() * 0.6f
        }
        return if (isProse(true) && isProse(false)) Gutter(at, end) else null
    }

    private val SPACE = Letter(' ', null, null)
    private const val SPACE_LEAST = 0.15f
    private const val GUTTER_LEAST = 0.8f
}
