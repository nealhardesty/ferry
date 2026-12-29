package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.viewers.plainText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Which viewer shows a file, and what of a text file can be read (SPEC §22). */
class TextTest {
    @Test
    fun `a text is read in the encoding it has, and what is none is refused`() {
        assertEquals("one\ntwo\n", plainText("one\r\ntwo\r\n".toByteArray()))
        assertEquals("Gr\u00fc\u00dfe \u26f4", plainText("Gr\u00fc\u00dfe \u26f4".toByteArray()))
        assertEquals("Gr\u00fc\u00dfe", plainText("Gr\u00fc\u00dfe".toByteArray(Charsets.ISO_8859_1)))
        assertEquals("a\ntwo", plainText(byteArrayOf(-1, -2) + "a\ntwo".toByteArray(Charsets.UTF_16LE)))
        assertEquals("a", plainText(byteArrayOf(0xEF.toByte(), 0xBB.toByte(), 0xBF.toByte()) + "a".toByteArray()))
        assertEquals("", plainText(ByteArray(0)))
        assertNull(plainText(byteArrayOf(1, 0, 2)))
    }

    @Test
    fun `each file goes to its viewer, and what has none to another app`() {
        assertEquals(Viewer.IMAGE, Viewer.of("a/b.c/Photo.JPG"))
        assertEquals(Viewer.TEXT, Viewer.of(".syncignore"))
        assertNull(Viewer.of("a.pdf/letter"))
        assertNull(Viewer.of("letter.docx"))
    }
}
