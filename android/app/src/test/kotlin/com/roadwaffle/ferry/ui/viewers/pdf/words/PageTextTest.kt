package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageTextTest {
    private fun PageText.said() = blocks.map { it.text }

    @Test
    fun `lines become paragraphs, and a word parted at the end of a line is whole again`() {
        val page =
            Printed()
                .lines(
                    "The quiet old harbour-",
                    "master wrote a long one.",
                    "Letters.",
                    "Next to it stood a tower",
                ).read()
        assertEquals(
            listOf("The quiet old harbourmaster wrote a long one. Letters.", "Next to it stood a tower"),
            page.said(),
        )
    }

    @Test
    fun `a short line that ends in a comma goes on with a small letter, and no other short line does`() {
        val page =
            Printed()
                .lines(
                    "It leaves when the tide is now",
                    "under two metres,",
                    "and from the west otherwise or",
                    "apples",
                    "pears,",
                    "Plums and many other fruits",
                ).read()
        assertEquals(
            listOf(
                "It leaves when the tide is now under two metres, and from the west otherwise or apples",
                "pears,",
                "Plums and many other fruits",
            ),
            page.said(),
        )
    }

    @Test
    fun `a heading is one by its size, and the number of the page is not text`() {
        val page =
            Printed()
                .line("On the sea", y = 60f, type = 20f)
                .lines("It begins with a long line", "here", "And there")
                .line("17", x = 190f, y = 580f)
                .read()
        assertEquals(listOf("On the sea", "It begins with a long line here", "And there"), page.said())
        assertEquals(listOf(true, false, false), page.blocks.map { it.isHeading })
        // It can still be found and selected.
        assertTrue("17" in page.text)
    }

    @Test
    fun `a line of small letters alone is as tall as the others`() {
        val page = Printed().lines("The Tall Ship Had Been Lost", "sea over sea, rain or even", "Tall Trees").read()
        assertEquals(1, page.blocks.size)
    }

    @Test
    fun `a line that is set in begins a paragraph, and so does a point of a list`() {
        val page =
            Printed()
                .lines("All of this line is filled up")
                .line("And this one begins anew now", x = 55f, y = 114f)
                .lines("• one thing that fills the line", "• and another one", y = 200f)
                .read()
        assertEquals(4, page.blocks.size)
    }

    @Test
    fun `a sentence knows where it stands on the page`() {
        val page = Printed().lines("One of them is here. Two be-", "gins now.").read()
        val sentences = page.sentences(3)
        assertEquals(listOf("One of them is here.", "Two begins now."), sentences.map { it.text })
        assertEquals(3, sentences.last().page)
        val parts = page.blocks[0].onPage(sentences.last().range)
        // "Two be" on the first line, without its hyphen, and all of the second.
        assertEquals(listOf("Two be", "gins now."), parts.map(page.text::substring))
        val marks = parts.flatMap(page::marks)
        assertEquals(2, marks.size)
        assertEquals(Offset(166f, 100f - 10.8f).x, marks[0].left, 0.1f)
        assertTrue(marks[1].top > marks[0].top && marks[1].left == 40f)
    }

    @Test
    fun `two columns that were drawn line by line are read one after the other`() {
        val left = listOf("the first column is", "read down to where", "it ends, and only", "then comes the next")
        val right = listOf("which stands on the", "right of it and goes", "on with the same old", "story to the end")
        val made = Printed()
        left.zip(right).forEachIndexed { index, (one, two) ->
            made.line("$one $two", y = 100f + index * 14, gaps = mapOf(one.length to 230f - 40 - one.length * 6))
        }
        val page = made.read()
        assertEquals((left + right).joinToString("\n"), page.text)
        assertEquals(1, page.blocks.size - 1)
    }

    @Test
    fun `a table stays in its rows`() {
        val made = Printed()
        listOf("Apples 12.50", "Pears 9.20", "Plums 4.10", "Cherries 7").forEachIndexed { index, row ->
            made.line(row, y = 100f + index * 14, gaps = mapOf(row.indexOf(' ') to 160f - row.indexOf(' ') * 6))
        }
        assertEquals("Apples 12.50\nPears 9.20\nPlums 4.10\nCherries 7", made.read().text)
    }

    @Test
    fun `letters that come each as a line of its own are put together again`() {
        val made = Printed()
        "so it goes".forEachIndexed { index, char ->
            if (char !=
                ' '
            ) {
                made.line("$char", x = 40f + index * 6, y = 100f)
            }
        }
        made.line("next", y = 114f)
        assertEquals("so it goes\nnext", made.read().text)
    }

    @Test
    fun `a page whose words stand is read as if it lay`() {
        for (turn in listOf(Turn.UPWARDS, Turn.DOWNWARDS)) {
            // The last line comes first, as the renderer has it.
            val page =
                Printed(Size(600f, 400f))
                    .line("and this is the second", y = 114f, turn = turn)
                    .line("This is the first line", y = 100f, turn = turn)
                    .read()
            assertEquals(listOf("This is the first line and this is the second"), page.said())
            val mark = page.marks(0..3).single()
            assertTrue("$turn", mark.height > mark.width)
            assertEquals(0..3, page.wordAt(mark.center))
        }
    }

    @Test
    fun `from right to left a paragraph is set in at its right`() {
        val page =
            Printed()
                .line("שלום לכל מי שקורא כאן", x = 40f, y = 100f)
                .line("וזה ממשיך את מה שהיה", x = 46f, y = 114f)
                .line("ופסקה חדשה מתחילה", x = 40f, y = 128f)
                .read()
        assertTrue(page.lines.all { it.isRightToLeft })
        assertEquals(2, page.blocks.size)
        // The first letter is at the right.
        val mark = page.marks(0..3).single()
        assertEquals(166f, mark.right, 1f)
        assertEquals(0, page.placeAt(Offset(300f, 98f)))
    }

    @Test
    fun `the word under a finger, and the place between two letters that is nearest to it`() {
        val page = Printed().lines("The harbour was quiet", "and so was the town").read()
        val word = page.wordAt(Offset(70f, 97f))!!
        assertEquals("harbour", page.text.substring(word))
        assertNull(page.wordAt(Offset(70f, 300f)))
        assertEquals(4, page.placeAt(Offset(65f, 97f)))
        // Beside the text, and under it.
        assertEquals(21, page.placeAt(Offset(390f, 97f)))
        assertEquals(page.text.length, page.placeAt(Offset(390f, 590f)))
    }

    @Test
    fun `what is copied runs on over the end of a line, and a paragraph is one`() {
        val page =
            Printed()
                .lines(
                    "The quiet old harbour-",
                    "master wrote a long one.",
                    "End.",
                    "Next to it stood",
                ).read()
        assertEquals("harbourmaster wrote a long one. End.\nNext", page.words(14 until page.text.indexOf(" to it")))
    }

    @Test
    fun `two taps fill the width with the column, and not with the one beside it`() {
        val page =
            Printed()
                .lines("left column one here", "left column two here", "left column last one")
                .lines("right column one here", "right column two here", x = 220f)
                .read()
        val column = page.columnAt(Offset(80f, 110f))
        assertNotNull(column)
        assertEquals(Rect(40f, 89.2f, 160f, 131f).width, column!!.width, 2f)
        assertNull(page.columnAt(Offset(80f, 400f)))
        // Nearly as wide as the page: nothing would be gained.
        val wide = Printed().lines("x".repeat(58), "x".repeat(58), x = 20f).read()
        assertNull(wide.columnAt(Offset(80f, 110f)))
    }

    @Test
    fun `a radical that stands for a letter is the letter`() {
        assertEquals("日本", Printed().lines("⽇本").read().text)
    }

    @Test
    fun `a page with a stamp on it has no words to read`() {
        assertFalse(Printed().lines("No 12").read().isReadable)
        assertTrue(Printed().lines("Chapter").read().isReadable)
        assertTrue(Printed().read().isEmpty)
    }

    @Test
    fun `letters are found where the renderer counts on without the end of a line`() {
        val text = "the old harbour-\r\nmaster was at the re-\r\nstaurant, and so on\r\nwith it"
        // As Android 17 counts: a line end after a hyphen has no number.
        val counted = text.replace("-\r\n", "-")
        val places = LetterPlaces(text) { counted.getOrNull(it)?.toString() }
        for (index in text.indices.filterNot { text[it].isWhitespace() }) {
            assertEquals("$index", text[index], counted[places.of(index)])
        }
        assertEquals(counted.lastIndex, places.of(text.lastIndex))
    }

    @Test
    fun `a letter that the renderer calls something else does not lead the rest astray`() {
        val text = "the office was not open"
        val places = LetterPlaces(text) { if (it == 5) "\uFB01" else text.getOrNull(it)?.toString() }
        for (index in text.indices.filterNot { text[it].isWhitespace() }) assertEquals(index, places.of(index))
    }
}
