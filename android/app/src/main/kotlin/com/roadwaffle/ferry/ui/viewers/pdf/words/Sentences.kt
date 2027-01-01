package com.roadwaffle.ferry.ui.viewers.pdf.words

import java.text.BreakIterator

/** A voice takes no more than some thousand letters at once, and a list without full stops should not be one mark. */
private const val LONGEST = 600

/** What is before a full stop that ends no sentence, and always has more after it. */
private val SHORT =
    setOf(
        "mr",
        "mrs",
        "ms",
        "dr",
        "prof",
        "st",
        "vs",
        "etc",
        "e.g",
        "i.e",
        "cf",
        "fig",
        "figs",
        "no",
        "nos",
        "vol",
        "pp",
        "p",
        "ch",
        "sec",
        "eq",
        "ed",
        "eds",
        "jr",
        "sr",
        "al",
        "z.b",
        "d.h",
        "bzw",
        "nr",
        "abb",
        "s",
        "usw",
        "vgl",
        "hr",
        "fr",
        "m",
        "mme",
        "av",
        "ej",
        "pág",
        "art",
    )

/** The sentences of a paragraph, without the spaces round them. What has neither letter nor number is not said. */
internal fun sentencesOf(text: String): List<IntRange> {
    val breaks = BreakIterator.getSentenceInstance()
    breaks.setText(text)
    val made = mutableListOf<IntRange>()
    var start = breaks.first()
    var end = breaks.next()
    while (end != BreakIterator.DONE) {
        if (!endsInShort(text, start, end)) {
            made += start until end
            start = end
        }
        end = breaks.next()
    }
    if (start < text.length) made += start until text.length
    return made
        .flatMap { parts(text, it) }
        .mapNotNull { trimmed(text, it) }
        .filter { range -> range.any { text[it].isLetterOrDigit() } }
}

/** "Mr. Smith" is no end of a sentence; nor is the letter of a name, as in "J. Smith". */
private fun endsInShort(
    text: String,
    start: Int,
    end: Int,
): Boolean {
    if (end >= text.length) return false
    val said = text.substring(start, end).trimEnd()
    if (!said.endsWith('.')) return false
    val word = said.dropLast(1).takeLastWhile { !it.isWhitespace() && it !in "([“\"" }
    return word.lowercase() in SHORT || (word.length == 1 && word[0].isUpperCase() && word != "I")
}

private fun parts(
    text: String,
    range: IntRange,
): List<IntRange> {
    val made = mutableListOf<IntRange>()
    var start = range.first
    while (range.last - start >= LONGEST) {
        val most = start + LONGEST
        val window = text.substring(start, most)
        val at =
            window.indexOfLast { it in ";:,،、，" }.takeIf { it > LONGEST / 2 }
                ?: window.indexOfLast(Char::isWhitespace).takeIf { it > 0 } ?: (LONGEST - 1)
        made += start..start + at
        start += at + 1
    }
    made += start..range.last
    return made
}

private fun trimmed(
    text: String,
    range: IntRange,
): IntRange? {
    val first = range.firstOrNull { !text[it].isWhitespace() } ?: return null
    return first..range.last { !text[it].isWhitespace() }
}
