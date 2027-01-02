package com.roadwaffle.ferry.ui.editor

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TextPagesTest {
    /** All the pages one after the other, each read alone. */
    private fun pages(file: ByteArray): List<String> {
        val size = file.size.toLong()

        fun read(page: Int) =
            TextPages.range(page, size).let { file.copyOfRange(it.first.toInt(), it.last.toInt() + 1) }
        val encoding = TextPages.encodingOf(read(0))!!
        return (0 until TextPages.count(size)).map { TextPages.text(it, size, read(it), encoding) }
    }

    @Test(timeout = 30_000)
    fun `a character that stands across the edge of a page is shown once and whole`() {
        for (char in listOf("\u00e9", "\u20ac", "\uD83D\uDEA2")) {
            val width = char.toByteArray().size
            for (before in 0..width) {
                val text = "x".repeat(TextPages.SIZE - before) + char + "y".repeat(40)
                val pages = pages(text.toByteArray())
                assertEquals("$char $before", text, pages.joinToString(""))
                assertEquals(2, pages.size)
            }
        }
    }

    @Test(timeout = 30_000)
    fun `a line ending across the edge is one line ending`() {
        for (before in 0..2) {
            val text = "x".repeat(TextPages.SIZE - before) + "\r\n" + "y".repeat(40)
            assertEquals("$before", text.replace("\r\n", "\n"), pages(text.toByteArray()).joinToString(""))
        }
    }

    @Test(timeout = 30_000)
    fun `UTF-16 is cut between its characters, whichever way round it is written`() {
        for (encoding in listOf(Encoding.UTF_16LE, Encoding.UTF_16BE)) {
            for (before in 0..3) {
                val text = "x".repeat(TextPages.SIZE / 2 - 1 - before) + "\uD83D\uDEA2\r\nafter"
                val pages = pages(encoding.markBytes + text.toByteArray(encoding.charset))
                assertEquals("$encoding $before", text.replace("\r\n", "\n"), pages.joinToString(""))
            }
        }
    }

    @Test(timeout = 30_000)
    fun `a file over the limit is read in pages of 256 KB`() {
        val line = "Every line of this is the same, \u00e9 included.\n"
        val text = line.repeat(6 * 1024 * 1024 / line.toByteArray().size)
        val file = text.toByteArray()
        assertTrue(file.size > TextFiles.EDIT_LIMIT)
        assertEquals((file.size + TextPages.SIZE - 1) / TextPages.SIZE, TextPages.count(file.size.toLong()))
        assertEquals(text, pages(file).joinToString(""))
    }

    @Test(timeout = 30_000)
    fun `Latin-1 and what is no text are told apart by the first page`() {
        val latin = ByteArray(TextPages.SIZE + 10) { 0xE9.toByte() }
        assertEquals("\u00e9".repeat(latin.size), pages(latin).joinToString(""))
        assertNull(TextPages.encodingOf(ByteArray(100)))
        assertEquals(1, TextPages.count(0))
    }
}
