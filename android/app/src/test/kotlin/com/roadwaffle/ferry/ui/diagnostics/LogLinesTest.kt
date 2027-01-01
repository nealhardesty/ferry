package com.roadwaffle.ferry.ui.diagnostics

import org.junit.Assert.assertEquals
import org.junit.Test

class LogLinesTest {
    private val log =
        """
        2027-01-15T08:00:00.123Z info  sync: run 14 began
        2027-01-15T08:00:01.000Z warn net: retry 2, timed out
        2027-01-15T08:00:02.000Z error sync: run 14 failed
        not a line of the log
        2027-01-15T08:00:03.000Z debug db: 3 rows
        """.trimIndent()

    private fun read(
        onlyProblems: Boolean = false,
        search: String = "",
        text: String = log,
    ) = LogPage.read(text.reader().buffered(), onlyProblems, search)

    @Test
    fun `the newest is first, and a line that is none is left out`() {
        assertEquals(listOf("debug", "error", "warn", "info"), read().lines.map { it.level })
        assertEquals(
            "run 14 began",
            read()
                .lines
                .last()
                .text
                .substringAfter(": "),
        )
    }

    @Test
    fun `problems and words narrow it together`() {
        assertEquals(listOf("error", "warn"), read(onlyProblems = true).lines.map { it.level })
        assertEquals(1, read(onlyProblems = true, search = " RUN 14 ").found)
        assertEquals(0, read(search = "nothing like it").found)
    }

    @Test
    fun `of a long log the newest are shown and all are counted`() {
        val text = (1..LogPage.MOST + 50).joinToString("\n") { "2027-01-15T08:00:00.000Z info a: $it" }
        val page = read(text = text)
        assertEquals(LogPage.MOST, page.lines.size)
        assertEquals(LogPage.MOST + 50, page.found)
        assertEquals("a: ${LogPage.MOST + 50}", page.lines.first().text)
    }
}
