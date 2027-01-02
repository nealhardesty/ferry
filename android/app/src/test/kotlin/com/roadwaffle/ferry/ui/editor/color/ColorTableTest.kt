package com.roadwaffle.ferry.ui.editor.color

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import kotlin.random.Random

/** However a text is changed, its colors end up as if it had been read from the top. */
class ColorTableTest {
    private val lexer = Language.of("a.rs").lexer!!

    private fun colors(table: ColorTable) =
        (0 until table.size).map { line ->
            table.line(line)?.let { one -> (0 until one.size).map { one.start(it) to one.ink(it) } }
        }

    private fun settle(
        table: ColorTable,
        lines: List<String>,
    ) {
        var from = 0
        var state = LineState()
        while (true) {
            val (index, open) = table.firstWrong(from, state) ?: break
            val inks = Inks()
            val end = lexer.line(lines[index], open, inks)
            table.put(index, LineColors.of(open, end, inks))
            from = index
            state = open
        }
    }

    @Test(timeout = 30_000)
    fun `colors after any change are those of a fresh look`() {
        val random = Random(7)
        val pieces = listOf("fn a() {", "/*", "*/", "\"x", "\"", "\n", "\n\n", "let b = 1;", "// c", " ", "r#\"", "\"#")
        var lines = List(40) { "let x$it = \"$it\"; // $it" }
        val table = ColorTable()
        table.reset(lines.size)
        settle(table, lines)
        repeat(600) { round ->
            val text = lines.joinToString("\n")
            val place = { at: Int ->
                text.substring(0, at).let {
                    it.count { c -> c == '\n' } to
                        at - (it.lastIndexOf('\n') + 1)
                }
            }
            if (random.nextInt(3) > 0 || text.length < 20) {
                val at = random.nextInt(text.length + 1)
                val piece = pieces.random(random)
                val (startLine, startColumn) = place(at)
                val changed = text.substring(0, at) + piece + text.substring(at)
                lines = changed.split('\n')
                val rows = piece.count { it == '\n' }
                val endColumn =
                    if (rows ==
                        0
                    ) {
                        startColumn + piece.length
                    } else {
                        piece.length - piece.lastIndexOf('\n') - 1
                    }
                table.inserted(startLine, startColumn, startLine + rows, endColumn)
            } else {
                val from = random.nextInt(text.length)
                val to = minOf(text.length, from + random.nextInt(60))
                val (startLine, startColumn) = place(from)
                val (endLine, endColumn) = place(to)
                lines = text.removeRange(from, to).split('\n')
                table.deleted(startLine, startColumn, endLine, endColumn)
            }
            assertEquals("round $round", lines.size, table.size)
            settle(table, lines)
            val fresh = ColorTable().also { it.reset(lines.size) }
            settle(fresh, lines)
            assertEquals("round $round", colors(fresh), colors(table))
            assertNull(table.firstWrong(0, LineState()))
        }
    }

    @Test(timeout = 30_000)
    fun `while one types the colors move along`() {
        val table = ColorTable()
        table.reset(1)
        settle(table, listOf("let a = 1;"))
        val before = colors(table)[0]!!
        table.inserted(0, 0, 0, 2)
        assertEquals(before.drop(1).map { it.first + 2 }, colors(table)[0]!!.takeLast(before.size - 1).map { it.first })
    }
}
