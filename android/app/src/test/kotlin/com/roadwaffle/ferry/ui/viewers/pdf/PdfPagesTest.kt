package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ReadingLayout

class PdfPagesTest {
    private fun all(spreads: Spreads) = (0 until spreads.size).map(spreads::pages)

    @Test
    fun `two pages, with and without the title page alone, and what is left over`() {
        val pairs = Spreads(5, ReadingLayout.DOUBLE, two = true)
        assertEquals(listOf(listOf(0, 1), listOf(2, 3), listOf(4)), all(pairs))
        val book = Spreads(6, ReadingLayout.DOUBLE_TITLE, two = true)
        assertEquals(listOf(listOf(0), listOf(1, 2), listOf(3, 4), listOf(5)), all(book))
        assertEquals(listOf(listOf(0), listOf(1), listOf(2)), all(Spreads(3, ReadingLayout.DOUBLE, two = false)))
    }

    @Test
    fun `every page is in the spread that is said to hold it`() {
        for (layout in listOf(ReadingLayout.SINGLE, ReadingLayout.DOUBLE, ReadingLayout.DOUBLE_TITLE)) {
            for (count in 1..9) {
                val spreads = Spreads(count, layout, layout.isTwo)
                assertEquals((0 until count).toList(), all(spreads).flatten())
                for (page in 0 until count) assertTrue(page in spreads.pages(spreads.of(page)))
            }
        }
    }

    @Test
    fun `an upright phone shows one page, on its side two, and so does a tablet`() {
        val a4 = Size(595f, 842f)
        assertFalse(roomForTwo(a4, Size(411f, 800f)))
        assertTrue(roomForTwo(a4, Size(891f, 360f)))
        assertTrue(roomForTwo(a4, Size(1280f, 750f)))
        assertFalse(roomForTwo(Size.Zero, Size(1280f, 750f)))
    }

    @Test
    fun `margins are cut alike and never into anything`() {
        val page = Size(600f, 800f)
        val usual =
            Trim.usual(
                listOf(Rect(60f, 80f, 540f, 700f), Rect(62f, 80f, 540f, 710f), Rect(60f, 90f, 200f, 700f)),
            )
        assertEquals(Rect(60f, 80f, 540f, 700f), usual)
        assertEquals(Rect(50f, 70f, 550f, 710f), Trim.box(page, Rect(100f, 100f, 300f, 300f), usual))
        assertEquals(Rect(10f, 70f, 550f, 790f), Trim.box(page, Rect(20f, 100f, 300f, 780f), usual))
        assertEquals(Rect(0f, 0f, 600f, 800f), Trim.box(page, null, null))
        assertEquals(Rect(0f, 0f, 600f, 800f), Trim.box(page, Rect(10f, 10f, 20f, 20f), null))
    }

    @Test
    fun `what is on a page is told from its paper, which need not be white`() {
        assertEquals(Rect(3f, 4f, 6f, 8f), Trim.filled(20, 30) { x, y -> if (x in 3..5 && y in 4..7) 10 else 230 })
        assertNull(Trim.filled(20, 30) { _, _ -> 200 })
    }
}
