package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import kotlin.math.ceil
import kotlin.math.floor

/** A page as Android's renderer gives it (SPEC §27, 2027-01-01): whole points, and boxes as high as the letters are. */
internal class Printed(
    private val size: Size = Size(400f, 600f),
) {
    private class Piece(
        val text: String,
        val x: Float,
        val y: Float,
        val type: Float,
        val turn: Turn,
        val gaps: Map<Int, Float>,
    )

    private val pieces = mutableListOf<Piece>()

    /** [gaps] widens the space at a letter: two columns that come as one line. [y] is the line the letters stand on. */
    fun line(
        text: String,
        x: Float = 40f,
        y: Float,
        type: Float = 12f,
        turn: Turn = Turn.NONE,
        gaps: Map<Int, Float> = emptyMap(),
    ) = apply { pieces += Piece(text, x, y, type, turn, gaps) }

    /** Lines one under the other, 14 apart. */
    fun lines(
        vararg texts: String,
        x: Float = 40f,
        y: Float = 100f,
    ) = apply { texts.forEachIndexed { index, text -> line(text, x, y + index * 14) } }

    fun letters(): PageLetters {
        val page = PageLetters(pieces.joinToString("\r\n") { it.text }, size)
        var index = 0
        for (piece in pieces) {
            val each = piece.type / 2
            val isLeft = piece.text.any(Char::isRightToLeft)
            var x = piece.x
            piece.text.forEachIndexed { at, char ->
                x += piece.gaps[at] ?: 0f
                if (char != ' ') {
                    val up = if (char in "bdfhklt" || char.isUpperCase() || char.isDigit()) 0.72f else 0.52f
                    val down = if (char in "gjpqy,") 0.21f else 0f
                    val from = if (isLeft) piece.x + piece.text.length * each - (x - piece.x) - each else x
                    val box =
                        Rect(
                            floor(from),
                            floor(piece.y - piece.type * up),
                            ceil(from + each - 1),
                            ceil(piece.y + piece.type * down),
                        )
                    page.put(index + at, piece.turn.back(box, size), piece.turn.back(Offset(from, piece.y), size))
                }
                x += each
            }
            index += piece.text.length + 2
        }
        return page
    }

    fun read() = PageText.of(letters())
}
