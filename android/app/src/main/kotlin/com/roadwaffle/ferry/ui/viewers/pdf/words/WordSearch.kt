package com.roadwaffle.ferry.ui.viewers.pdf.words

import java.text.Normalizer

/** A word parted by the end of a line: its hyphen and the line's end are one sign, which a search may pass over. */
private const val PARTED = '\u0001'

/** A text with neither capitals nor accents, and for each of its letters the one it came from. */
private class Folded(
    val text: String,
    val at: IntArray,
)

private fun fold(text: String): Folded {
    val made = StringBuilder(text.length)
    val at = ArrayList<Int>(text.length)
    var index = 0
    while (index < text.length) {
        val char = text[index]
        val next = text.getOrNull(index + 1)
        val after = text.getOrNull(index + 2)
        val isParted =
            char in "-\u2010" && next == '\n' && after?.isLetter() == true && index > 0 && text[index - 1].isLetter()
        val isTogether = char == '\n' && index > 0 && next != null && isWrittenTogether(text[index - 1], next)
        if (isParted || isTogether) {
            made.append(PARTED)
            at += index
            index += if (isParted) 2 else 1
            continue
        }
        for (one in plain(char)) {
            made.append(one)
            at += index
        }
        index++
    }
    return Folded(made.toString(), at.toIntArray())
}

private fun plain(char: Char): String =
    when (char) {
        in 'a'..'z', in '0'..'9', ' ', '\n' -> {
            char.toString()
        }

        '’', '‘', 'ʼ' -> {
            "'"
        }

        '“', '”', '„', '«', '»' -> {
            "\""
        }

        '–', '—', '‐', '‑' -> {
            "-"
        }

        '\u00AD' -> {
            ""
        }

        else -> {
            if (char.isSurrogate()) {
                char.toString()
            } else {
                Normalizer
                    .normalize(char.toString(), Normalizer.Form.NFKD)
                    .filter { Character.getType(it) != Character.NON_SPACING_MARK.toInt() }
                    .lowercase()
                    .filter { Character.getType(it) != Character.NON_SPACING_MARK.toInt() }
            }
        }
    }

/**
 * Looks for words in the text of a page (SPEC §22.10): in capitals or not, with or without accents, over the end of a
 * line, and in a word that is parted there. Android's own search does most of that, and not for every letter or page
 * (SPEC §27, 2027-01-01).
 */
internal class WordSearch private constructor(
    private val words: List<String>,
) {
    private val pattern =
        Regex(
            words.joinToString("\\s+") { word ->
                word.map { if (it == '-') "(?:-|$PARTED)" else Regex.escape(it.toString()) }.joinToString("$PARTED?")
            },
        )

    fun matches(text: String): List<IntRange> {
        val folded = fold(text)
        return pattern
            .findAll(folded.text)
            .map { folded.at[it.range.first]..folded.at[it.range.last] }
            .toList()
    }

    /** Whether the renderer's own text has all the words, in any order: only then is the page put together. */
    fun mayBeIn(raw: String): Boolean {
        val all = fold(raw).text.filter { !it.isWhitespace() && it != '-' && it != PARTED }
        return words.all { it.filter { char -> char != '-' } in all }
    }

    companion object {
        /** Null when there is nothing to look for. */
        fun of(query: String): WordSearch? {
            val words = fold(query.trim()).text.split(Regex("\\s+")).filter(String::isNotEmpty)
            return if (words.isEmpty()) null else WordSearch(words)
        }
    }
}
