package com.roadwaffle.ferry.words

import com.roadwaffle.ferry.words.GitText.Kind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GitTextTest {
    private fun marks(source: String): List<Pair<Kind, String>> =
        GitText.of(source).let { read -> read.spans.map { it.kind to read.text.substring(it.start, it.end) } }

    @Test
    fun `emphasis, code and links are read, and every line stays a line`() {
        val read = GitText.of("**Fixes** the *slow*\nlist, see `a*b*c` and [the __notes__](https://example.com/a_b).")
        assertEquals("Fixes the slow\nlist, see a*b*c and the notes.", read.text)
        assertEquals(
            listOf(
                Kind.STRONG to "Fixes",
                Kind.STRESSED to "slow",
                Kind.CODE to "a*b*c",
                Kind.STRONG to "notes",
                Kind.LINK to "the notes",
            ),
            read.spans.map { it.kind to read.text.substring(it.start, it.end) },
        )
        assertEquals("https://example.com/a_b", read.spans.last().to)
    }

    @Test
    fun `what only looks like emphasis is text`() {
        for (plain in listOf(
            "2 * 3 * 4",
            "a snake_case_name",
            "**open",
            "`open",
            "a ** b ** c",
            "* one\n* two",
            "[x]",
        )) {
            assertEquals(plain, GitText.of(plain).text)
            assertTrue(plain, marks(plain).isEmpty())
        }
        assertEquals("*not*", GitText.of("""\*not\*""").text)
        assertTrue(marks("*one\n\ntwo*").isEmpty())
    }

    @Test
    fun `an address is a link without what follows it, and only the web is one`() {
        val bare = GitText.of("See https://example.com/x?a=1, or (https://example.com/y).")
        assertEquals("See https://example.com/x?a=1, or (https://example.com/y).", bare.text)
        assertEquals(listOf("https://example.com/x?a=1", "https://example.com/y"), bare.spans.map { it.to })
        assertTrue(marks("[a](javascript:alert(1)) [b](file:///sdcard/x) [c](../docs)").isEmpty())
    }

    @Test
    fun `a picture is only named, and what was hidden is not shown`() {
        val read = GitText.of("<!-- a template\nsays so -->Before ![the list](https://example.com/p.png) after")
        assertEquals("Before the list after", read.text)
        assertTrue(read.spans.isEmpty())
    }
}
