package com.roadwaffle.ferry.ui.viewers.pdf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PdfPageRangeTest {
    @Test
    fun `numbers and ranges, in the order given and each once`() {
        val read = { text: String -> PdfPageRange.pages(text, 12) }
        assertEquals(listOf(2, 7, 8, 9, 10, 11), read("3, 8–12"))
        assertEquals(listOf(4, 0, 1, 2), read(" 5;1-3 , 2,"))
        assertEquals(listOf(0), read("1—1"))
        for (wrong in listOf("", " ", ",", "0", "13", "3-", "-3", "5-3", "1-2-3", "a", "1 2", "1–13", "99999999999")) {
            assertNull(wrong, read(wrong))
        }
    }

    @Test
    fun `the words for pages, and the name of the new file`() {
        assertEquals("4", PdfPageRange.words(listOf(3)))
        assertEquals("4–6", PdfPageRange.words(listOf(3, 4, 5)))
        assertEquals("Report p4", PdfPageRange.name("Report.PDF", listOf(3)))
        assertEquals("Report p4.pdf", PdfPageRange.file(" Report p4 "))
        assertEquals("a.pdf", PdfPageRange.file("a.pdf"))
        for (wrong in listOf("", "  ", "a/b", "..", ".")) assertNull(wrong, PdfPageRange.file(wrong))
    }
}
