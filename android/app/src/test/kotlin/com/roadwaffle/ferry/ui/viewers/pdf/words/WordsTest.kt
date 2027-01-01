package com.roadwaffle.ferry.ui.viewers.pdf.words

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WordsTest {
    private fun found(
        query: String,
        text: String,
    ) = WordSearch.of(query)!!.matches(text).map(text::substring)

    @Test
    fun `capitals and accents make no difference, and words are found over the end of a line`() {
        val text = "Das Café am\nHafen hat eine Ärzt-\nin und 30 m²."
        assertEquals(listOf("Café"), found("CAFE", text))
        assertEquals(listOf("Café"), found("café", text))
        assertEquals(listOf("am\nHafen"), found("am  hafen", text))
        assertEquals(listOf("Ärzt-\nin"), found("arztin", text))
        assertEquals(listOf("Ärzt-\nin"), found("Ärzt-in", text))
        assertEquals(emptyList<String>(), found("amhafen", text))
    }

    @Test
    fun `signs are signs, and quotes and dashes are alike`() {
        assertEquals(listOf("don’t"), found("don't", "I don’t (know)."))
        assertEquals(listOf("(know)."), found("(know).", "I don’t (know)."))
        assertEquals(listOf("3–4"), found("3-4", "pages 3–4"))
        assertEquals(listOf("日\n本"), found("日本", "日\n本"))
        assertNull(WordSearch.of("   "))
    }

    @Test
    fun `a page is put together only where the renderer's text has the words`() {
        val search = WordSearch.of("old ärztin")!!
        assertTrue(search.mayBeIn("An OLD\r\nÄrzt-\r\nin"))
        assertFalse(search.mayBeIn("An old doctor"))
    }

    @Test
    fun `sentences end where they end, and not at a short word`() {
        val text = "Mr. Smith went to J. Brown. It rained! … Did it? 12."
        assertEquals(
            listOf("Mr. Smith went to J. Brown.", "It rained!", "Did it?", "12."),
            sentencesOf(text).map { text.substring(it).trimStart('…', ' ') },
        )
    }

    @Test
    fun `a sentence too long for a voice is parted at a space, and nothing is lost`() {
        val text = (1..400).joinToString(" ") { "word$it" }
        val parts = sentencesOf(text)
        assertTrue(parts.size > 3 && parts.all { it.count() <= 600 })
        assertEquals(text, parts.joinToString(" ") { text.substring(it) })
        val dense = "字".repeat(1500)
        assertEquals(dense, sentencesOf(dense).joinToString("") { dense.substring(it) })
    }

    @Test
    fun `the language of a page is told by its smallest words and its letters`() {
        val texts =
            mapOf(
                "en" to "The harbour was quiet that morning, and it is not known who was the first to see the ship.",
                "de" to "Der Hafen war an diesem Morgen still, und es ist nicht bekannt, wer das Schiff zuerst sah.",
                "fr" to
                    "Le port était calme ce matin et on ne sait pas qui a vu le navire dans la brume avec les autres.",
                "es" to "El puerto estaba tranquilo y no se sabe quién fue el primero en ver el barco con los otros.",
                "it" to "Il porto era tranquillo e non si sa chi è stato il primo a vedere la nave con gli altri.",
                "nl" to "De haven was stil en het is niet bekend wie van hen het schip voor het eerst zag.",
                "ru" to "В то утро в гавани было тихо, и никто не знает, кто первым увидел корабль.",
                "he" to "הנמל היה שקט באותו בוקר ואיש אינו יודע מי ראה",
                "ja" to "その朝、港は静かだった。誰が最初に船を見たのか分からない。",
                "zh" to "那天早晨港口很安静没有人知道是谁先看到了那艘船",
            )
        for ((language, text) in texts) assertEquals(language, Language.of(text))
        assertNull(Language.of("12 40 7"))
        assertNull(Language.of("Xyzzy plugh frotz blorb gnusto rezrov nitfol"))
    }
}
