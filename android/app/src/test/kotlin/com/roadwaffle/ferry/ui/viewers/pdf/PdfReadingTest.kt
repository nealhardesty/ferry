package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import com.roadwaffle.ferry.ui.viewers.pdf.file.Chapter
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The rules of reading that need no document: paper, edges, the line through the book, and what is left. */
class PdfReadingTest {
    /** What a color of the page, from 0 to 1, becomes. */
    private fun ReadingPaper.print(
        red: Float,
        green: Float,
        blue: Float,
    ): FloatArray {
        val by = matrix ?: return floatArrayOf(red, green, blue)
        return FloatArray(3) {
            by[it * 5] * red + by[it * 5 + 1] * green + by[it * 5 + 2] * blue + by[it * 5 + 4] / 255
        }
    }

    @Test
    fun `white paper becomes the paper that was chosen, and print stays readable on it`() {
        for (paper in ReadingPaper.entries) {
            val white = paper.print(1f, 1f, 1f)
            assertArrayEquals(floatArrayOf(paper.color.red, paper.color.green, paper.color.blue), white, 0.005f)
        }
        assertArrayEquals(floatArrayOf(0f, 0f, 0f), ReadingPaper.SEPIA.print(0f, 0f, 0f), 0.001f)
        assertArrayEquals(floatArrayOf(1f, 1f, 1f), ReadingPaper.BLACK.print(0f, 0f, 0f), 0.001f)
        assertArrayEquals(floatArrayOf(1f, 1f, 1f), ReadingPaper.GRAY.print(0f, 0f, 0f), 0.001f)
        // The opposite, and then laid on 18 % gray: 1 - (1 - 0.18) * (1 - 0.75).
        assertEquals(0.795f, ReadingPaper.GRAY.print(0.25f, 0f, 0f)[0], 0.001f)
    }

    @Test
    fun `automatic paper follows the system, and the bars follow the paper`() {
        assertEquals(ReadingPaper.BLACK, ReadingPaper.AUTO.shown(systemIsDark = true))
        assertEquals(ReadingPaper.WHITE, ReadingPaper.AUTO.shown(systemIsDark = false))
        assertEquals(ReadingPaper.SEPIA, ReadingPaper.SEPIA.shown(systemIsDark = true))
        assertEquals(listOf(null, false, true, true, null), ReadingPaper.entries.map { it.bars })
        assertEquals(ReadingPaper.WHITE, ReadingPaper.of("a paper of next year"))
    }

    @Test
    fun `pictures keep their colors, and a scan, a drawing in pieces and an ornament do not`() {
        val page = Size(600f, 800f)
        val photo = Rect(100f, 100f, 400f, 300f)
        assertEquals(listOf(photo), Pictures.kept(listOf(photo, Rect(0f, 0f, 20f, 20f)), page))
        assertEquals(emptyList<Rect>(), Pictures.kept(listOf(Rect(0f, 0f, 600f, 800f)), page))
        val pieces = List(41) { Rect(0f, it * 25f % 700, 30f, it * 25f % 700 + 25f) }
        assertEquals(emptyList<Rect>(), Pictures.kept(pieces, page))
        assertEquals(40, Pictures.kept(pieces.drop(1), page).size)
        // What hangs over the edge counts as far as it is on the page; what is beside it not at all.
        assertEquals(
            listOf(Rect(500f, 0f, 600f, 100f)),
            Pictures.kept(listOf(Rect(500f, -50f, 900f, 100f), Rect(700f, 0f, 900f, 200f)), page),
        )
    }

    @Test
    fun `a fifth of the width turns, and never more than 110`() {
        assertEquals(listOf(-1, 0, 1), listOf(80f, 200f, 320f).map { edgeTurn(it, 400f, rightToLeft = false) })
        assertEquals(listOf(1, 0, -1), listOf(80f, 200f, 320f).map { edgeTurn(it, 400f, rightToLeft = true) })
        assertEquals(listOf(-1, 0, 0, 1), listOf(110f, 111f, 889f, 890f).map { edgeTurn(it, 1000f, false) })
    }

    @Test
    fun `every page is found again where it lies on the line, either way`() {
        for (turned in listOf(false, true)) {
            for (count in listOf(1, 2, 7, 1000)) {
                for (page in 0 until count) assertEquals(page, pageAt(partOf(page, count, turned), count, turned))
            }
        }
        assertEquals(1f, partOf(0, 10, turned = true))
        assertEquals(9, pageAt(1.4f, 10, turned = false))
        assertEquals(0, pageAt(-3f, 10, turned = false))
    }

    @Test
    fun `strokes stand for chapters of the top level, and not when they would be a fence`() {
        val book = listOf(Chapter("Cover", 0, 0), Chapter("One", 4, 0), Chapter("A part", 6, 1), Chapter("Two", 9, 0))
        assertEquals(listOf(4, 9), strokes(book))
        assertEquals(40, strokes(List(40) { Chapter("$it", it + 1, 0) }).size)
        assertTrue(strokes(List(41) { Chapter("$it", it + 1, 0) }).isEmpty())
        assertEquals(3, chapterEnd(book, 0, 12))
        assertEquals(5, chapterEnd(book, 4, 12))
        assertEquals(11, chapterEnd(book, 10, 12))
        assertEquals(11, chapterEnd(emptyList(), 0, 12))
    }

    @Test
    fun `what is left is never nothing, and what is begun never done`() {
        assertEquals(1, minutes(0, 90_000))
        assertEquals(1, minutes(1, 10_000))
        assertEquals(15, minutes(10, 90_000))
        assertEquals(99, percent(239, 240))
        assertEquals(1, percent(0, 4000))
        assertEquals(50, percent(5, 12))
        assertEquals(99, percent(3, 0))
    }

    @Test
    fun `scrolling by itself goes by the height and the time, and makes no leap after a pause`() {
        assertEquals(30f, SelfScroll.step(30, 1000, 1f) * 10, 0.01f)
        assertEquals(SelfScroll.step(30, 1000, 0.1f), SelfScroll.step(30, 1000, 9f), 0f)
        assertEquals(0f, SelfScroll.step(30, 1000, -1f), 0f)
    }

    @Test
    fun `something on a page stands where its part of the page is drawn`() {
        val part = Rect(100f, 200f, 300f, 600f)
        assertEquals(Rect(50f, 50f, 100f, 100f), Rect(200f, 300f, 300f, 400f).onScreen(part, Size(100f, 200f)))
        assertNull(ReadingPaper.WHITE.filter)
    }
}
