package com.roadwaffle.ferry.ui.help

import com.roadwaffle.ferry.ui.help.HelpWords.Kind
import com.roadwaffle.ferry.ui.help.HelpWords.Span
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HelpTextTest {
    private fun block(text: String) = HelpBlock.of(text).single()

    private fun page(
        topic: HelpTopic,
        title: String,
        body: String,
    ) = HelpPage.of(topic, "# $title\n\n*About it.*\n\n$body\n")

    @Test
    fun wordsKeepWhatIsSpecialAboutThem() {
        assertEquals(
            HelpWords(
                "Tap Sync Now, see *.tmp or Vaults.",
                listOf(
                    Span(Kind.NAME, 4, 12),
                    Span(Kind.CODE, 18, 23),
                    Span(Kind.LINK, 27, 33, "help:vaults"),
                ),
            ),
            HelpWords.of("Tap **Sync Now**, see `*.tmp` or [Vaults](help:vaults)."),
        )
    }

    @Test
    fun whatIsNotFinishedIsText() {
        for (text in listOf("2 * 3", "a ** b", "[no link] (here)", "one ` alone", "****")) {
            assertEquals(text, HelpWords.of(text).text)
        }
    }

    @Test
    fun aNameInsideALinkIsBoth() {
        val words = HelpWords.of("[**Trash**](help:conflicts#trash)")
        assertEquals("Trash", words.text)
        assertEquals(listOf("Trash"), words.names())
        assertEquals(listOf("help:conflicts#trash"), words.links())
    }

    @Test
    fun blocksAreRead() {
        assertEquals("two-panes", (block("### Two panes") as HelpBlock.Heading).anchor)
        assertEquals("what-s-new", HelpBlock.anchorOf("What's new?"))
        assertEquals(
            listOf("one", "two goes on"),
            (block("- one\n- two\n  goes on") as HelpBlock.Points).items.map { it.text },
        )
        val steps = block("1. one\n2. two\n10. ten") as HelpBlock.Points
        assertTrue(steps.numbered && steps.items.size == 3)
        val careful = block("> **Caution:** Keep a copy.\n> Always.") as HelpBlock.Callout
        assertTrue(careful.caution)
        assertEquals("Keep a copy. Always.", careful.text.text)
        assertEquals(false, (block("> **Note:** Fine.") as HelpBlock.Callout).caution)
        val table = block("| A | B |\n|---|---|\n| 1 | |\n| 3 | 4 |") as HelpBlock.Table
        assertEquals(listOf(listOf("1", ""), listOf("3", "4")), table.rows.map { row -> row.map { it.text } })
    }

    @Test
    fun foldingKeepsEveryLetterWhereItIs() {
        for (text in listOf(
            "Café",
            "İstanbul",
            "ﬁ ß Ǆ",
            "Don’t",
            "한국",
            "🛳 x",
        )) {
            assertEquals(text, text.length, HelpSearch.fold(text).length)
        }
        assertEquals("cafe don't", HelpSearch.fold("CAFÉ Don’t"))
    }

    @Test
    fun aSearchWantsEveryWordAndPutsTitlesFirst() {
        val pages =
            listOf(
                page(HelpTopic.SYNC, "How a sync works", "A vault is encrypted.\n\nIt locks by itself."),
                page(HelpTopic.VAULTS, "Vaults", "Locking happens.\n\n## Locking a vault\n\nAfter ten minutes."),
            )
        assertEquals(
            listOf(HelpTopic.VAULTS, HelpTopic.SYNC),
            HelpSearch.find(pages, "VAULT lock").map { it.page.topic },
        )
        assertEquals(listOf(HelpTopic.VAULTS), HelpSearch.find(pages, "vault minutes").map { it.page.topic })
        assertEquals(emptyList<HelpHit>(), HelpSearch.find(pages, "submarine"))
        assertEquals(emptyList<HelpHit>(), HelpSearch.find(pages, "  "))
        // It opens where the most of the words are.
        assertEquals(1, pages[1].blockAt("", "vault locking"))
        assertEquals(1, pages[1].blockAt("locking-a-vault", ""))
        assertNull(pages[1].blockAt("", ""))
    }

    @Test
    fun aLongTextIsCutRoundWhatWasFound() {
        val long = "word ".repeat(60) + "needle " + "after ".repeat(60)
        val line = HelpSearch.find(listOf(page(HelpTopic.GIT, "Git", long)), "needle").single().line
        assertTrue(line, line.startsWith("…word") && line.endsWith("after…") && "needle" in line && line.length < 200)
    }

    @Test
    fun aLongWordDoesNotCutTheLineShort() {
        val line =
            HelpSearch
                .find(
                    listOf(page(HelpTopic.GIT, "Git", "x".repeat(500) + "needle")),
                    "needle",
                ).single()
                .line
        assertTrue(line, "needle" in line)
    }

    @Test
    fun foundWordsNeverLieOverEachOther() {
        assertEquals(listOf(0..3, 5..8), HelpSearch.places("Sync sync", listOf("sync", "syn", "nc")))
    }
}
