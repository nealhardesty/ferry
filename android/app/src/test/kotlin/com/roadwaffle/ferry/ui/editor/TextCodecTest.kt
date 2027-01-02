package com.roadwaffle.ferry.ui.editor

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class TextCodecTest {
    private fun bytes(vararg values: Int) = ByteArray(values.size) { values[it].toByte() }

    private fun file(
        text: String,
        encoding: Encoding,
        mark: Boolean,
    ) = (if (mark) encoding.markBytes else ByteArray(0)) + text.toByteArray(encoding.charset)

    @Test(timeout = 30_000)
    fun `every encoding with every line ending comes back byte for byte`() {
        for (encoding in Encoding.entries) {
            val marks =
                when (encoding) {
                    Encoding.UTF_8 -> listOf(false, true)
                    Encoding.LATIN_1 -> listOf(false)
                    else -> listOf(true)
                }
            for (mark in marks) {
                for (ending in Ending.entries) {
                    val words =
                        if (encoding ==
                            Encoding.LATIN_1
                        ) {
                            "caf\u00e9\n\nna\u00efve\n"
                        } else {
                            "caf\u00e9 \uD83D\uDEA2\n\n\u6e21\u3057\n"
                        }
                    val file = file(words.replace("\n", ending.text), encoding, mark)
                    val read = TextCodec.decode(file)!!
                    assertEquals("$encoding $mark $ending", words, read.text)
                    assertEquals(TextFormat(encoding, mark, ending), read.format)
                    assertArrayEquals("$encoding $mark $ending", file, TextCodec.encode(read.text, read.format))
                }
            }
        }
    }

    @Test(timeout = 30_000)
    fun `an empty file and one that is only a mark stay what they are`() {
        for (file in listOf(ByteArray(0)) +
            listOf(Encoding.UTF_8, Encoding.UTF_16LE, Encoding.UTF_16BE).map { it.markBytes }) {
            val read = TextCodec.decode(file)!!
            assertEquals("", read.text)
            assertArrayEquals(file, TextCodec.encode("", read.format))
        }
    }

    @Test(timeout = 30_000)
    fun `mixed endings become the one most lines have`() {
        fun ending(text: String) = TextCodec.decode(text.toByteArray())!!.format.ending
        assertEquals(Ending.CRLF, ending("a\r\nb\r\nc\n"))
        assertEquals(Ending.LF, ending("a\nb\nc\r\nd"))
        assertEquals(Ending.LF, ending("one\rtwo\nthree\nfour"))
        assertEquals(Ending.CR, ending("a\rb\rc"))
        assertEquals(Ending.LF, ending("no line ends"))
        assertEquals("a\nb\nc\nd", TextCodec.decode("a\r\nb\rc\nd".toByteArray())!!.text)
    }

    @Test(timeout = 30_000)
    fun `what is no text is not opened as one`() {
        assertNull(TextCodec.decode(bytes(0x50, 0x4B, 0, 0, 1)))
        assertNotNull("UTF-16 is full of zeros", TextCodec.decode(file("ab", Encoding.UTF_16LE, mark = true)))
    }

    @Test(timeout = 30_000)
    fun `a mark that lies does not lose a byte`() {
        // Half a character after the mark of UTF-16: shown byte for byte, and written back as it was.
        val file = bytes(0xFF, 0xFE, 0x41)
        val read = TextCodec.decode(file)!!
        assertEquals(Encoding.LATIN_1, read.format.encoding)
        assertArrayEquals(file, TextCodec.encode(read.text, read.format))
    }

    @Test(timeout = 30_000)
    fun `text that no longer fits Latin-1 is saved as UTF-8`() {
        val read = TextCodec.decode(bytes(0x63, 0xE9))!!
        assertEquals("c\u00e9", read.text)
        val now = read.text + "\u20ac"
        assertEquals(Encoding.UTF_8, TextCodec.formatFor(now, read.format).encoding)
        assertArrayEquals(now.toByteArray(), TextCodec.encode(now, read.format))
        assertArrayEquals(bytes(0xE9), TextCodec.encode("\u00e9", read.format))
    }
}
