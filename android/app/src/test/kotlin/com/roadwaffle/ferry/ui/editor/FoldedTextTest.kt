package com.roadwaffle.ferry.ui.editor

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Random

class FoldedTextTest {
    private fun FoldedText.check(wanted: String) {
        assertEquals(wanted, plain())
        assertEquals(wanted.length, plainLength)
        assertEquals((0 until lineCount).count(::isFolded), folds)
        for (line in 0 until lineCount) {
            assertTrue("line $line has ${getColumnCount(line)}", getColumnCount(line) <= FoldedText.LONGEST)
            assertFalse("line $line is an empty piece", isContinued(line) && getColumnCount(line) == 0)
        }
    }

    @Test(timeout = 30_000)
    fun `a text with lines as people write them is left alone`() {
        val text = "one\n" + "x".repeat(FoldedText.LONGEST) + "\n\nlast"
        val folded = FoldedText(text)
        assertEquals(0, folded.folds)
        assertEquals(text, folded.toString())
        folded.check(text)
    }

    @Test(timeout = 30_000)
    fun `an endless line stands in pieces, and nobody outside sees them`() {
        val text = "a\n" + "word, ".repeat(5000) + "\nb"
        val folded = FoldedText(text)
        assertTrue(folded.folds > 10)
        folded.check(text)
        assertEquals("the lines of the file are counted, not the pieces", 3, folded.numbers)
        assertEquals(3, folded.numberOf(folded.lineCount - 1))
        assertEquals(1..folded.folds + 1, folded.linesOf(2))
        assertEquals(folded.lineCount - 1..folded.lineCount - 1, folded.linesOf(3))
    }

    @Test(timeout = 30_000)
    fun `no character is cut in two`() {
        val text = "\uD83D\uDEA2".repeat(9000)
        val folded = FoldedText(text)
        for (line in 0 until folded.lineCount) assertEquals(0, folded.getColumnCount(line) % 2)
        folded.check(text)
    }

    @Test(timeout = 30_000)
    fun `deleting at a fold deletes the letter there`() {
        val text = "x".repeat(9000) + "y"
        val folded = FoldedText(text)
        val end = folded.getColumnCount(0)
        folded.cursor.set(1, 0)
        folded.delete(0, end, 1, 0)
        folded.check(text.drop(1))
        folded.undo()
        folded.check(text)
        folded.cursor.set(0, end)
        folded.delete(end, end + 1)
        folded.check(text.drop(1))
    }

    @Test(timeout = 30_000)
    fun `undoing what was put in does not bring back what was deleted before`() {
        val folded = FoldedText("one two")
        folded.delete(0, 0, 0, 4)
        folded.replace(0, 0, 0, 0, "x")
        folded.undo()
        folded.check("two")
        folded.undo()
        folded.check("one two")
    }

    /** Whatever is typed, pasted and deleted, the text is what a plain one would be, and every step can be undone. */
    @Test(timeout = 30_000)
    fun `random changes, all undone and done again`() {
        val random = Random(11)

        fun piece(): String =
            when (random.nextInt(6)) {
                0 -> "\n"
                1 -> "z".repeat(random.nextInt(9000))
                2 -> "ab\ncd\n"
                3 -> "\n" + "q,".repeat(random.nextInt(3000)) + "\n"
                4 -> "\uD83D\uDEA2"
                else -> "k"
            }
        repeat(40) {
            val first = (0..random.nextInt(4)).joinToString("") { piece() }
            val model = StringBuilder(first)
            val folded = FoldedText(first)
            folded.cursor
            val states = mutableListOf(first)

            /** The place in the folded text, and sometimes the one on the other side of a fold. */
            fun place(plain: Int): Int {
                var left = plain
                var at = 0
                val whole = folded.toString()
                while (left > 0 || (at < whole.length && whole[at] == '\r' && random.nextBoolean())) {
                    if (whole[at] != '\r') left--
                    at++
                }
                return at
            }
            repeat(25) {
                val from = random.nextInt(model.length + 1)
                val to =
                    minOf(
                        model.length,
                        from + if (random.nextInt(3) == 0) random.nextInt(6000) else random.nextInt(4),
                    )
                // Nobody can stand in the middle of a character.
                if (listOf(from, to).none { it < model.length && model[it].isLowSurrogate() }) {
                    val a = place(from)
                    val b = maxOf(a, place(to))
                    val inserted = piece()
                    val start = folded.indexer.getCharPosition(a).fromThis()
                    val end = folded.indexer.getCharPosition(b).fromThis()
                    val onlyFold = from == to && a != b
                    when (random.nextInt(3)) {
                        0 -> {
                            folded.insert(start.line, start.column, inserted)
                            model.insert(from, inserted)
                        }

                        1 -> {
                            if (!onlyFold) {
                                folded.delete(start.line, start.column, end.line, end.column)
                                model.delete(from, to)
                            }
                        }

                        else -> {
                            folded.replace(start.line, start.column, end.line, end.column, inserted)
                            model.replace(from, to, inserted)
                        }
                    }
                    folded.check(model.toString())
                    if (states.last() != model.toString()) states += model.toString()
                }
            }
            while (folded.canUndo()) folded.undo()
            folded.check(first)
            while (folded.canRedo()) folded.redo()
            folded.check(model.toString())
        }
    }

    @Test(timeout = 30_000)
    fun `carriage returns never come in from outside`() {
        val folded = FoldedText("ab")
        folded.insert(0, 1, "1\r\n2\r3")
        folded.check("a1\n2\n3b")
    }

    @Test(timeout = 30_000)
    fun `what was copied for another thread does not change any more`() {
        val folded = FoldedText("before")
        val copy = folded.snapshot()
        folded.insert(0, 0, "not ")
        assertEquals("before", FoldedText.plain(copy))
        assertEquals("not before", folded.plain())
    }
}
