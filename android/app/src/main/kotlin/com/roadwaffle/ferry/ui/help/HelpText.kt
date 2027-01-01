package com.roadwaffle.ferry.ui.help

/** A run of text in a page, and what is special about parts of it. */
data class HelpWords(
    val text: String,
    val spans: List<Span> = emptyList(),
) {
    enum class Kind {
        /** The name of something on the screen, and nothing else: a test looks each one up in the app's strings. */
        NAME,
        STRESSED,
        CODE,
        LINK,
    }

    data class Span(
        val kind: Kind,
        val start: Int,
        val end: Int,
        /** Where a link leads. */
        val to: String? = null,
    )

    fun names(): List<String> = spans.filter { it.kind == Kind.NAME }.map { text.substring(it.start, it.end) }

    fun links(): List<String> = spans.mapNotNull { it.to }

    companion object {
        private val LINK = Regex("\\[([^]]+)]\\(([^)\\s]+)\\)")

        /** Reads `**a name**`, `*stress*`, `` `code` `` and `[words](address)`. Anything else is text. */
        fun of(source: String): HelpWords {
            val text = StringBuilder()
            val spans = mutableListOf<Span>()
            read(source, text, spans)
            return HelpWords(text.toString(), spans)
        }

        private fun read(
            source: String,
            text: StringBuilder,
            spans: MutableList<Span>,
        ) {
            var at = 0
            while (at < source.length) {
                val link = if (source[at] == '[') LINK.matchAt(source, at) else null
                if (link != null) {
                    val start = text.length
                    read(link.groupValues[1], text, spans)
                    spans += Span(Kind.LINK, start, text.length, link.groupValues[2])
                    at = link.range.last + 1
                    continue
                }
                val fence = listOf("`", "**", "*").firstOrNull { source.startsWith(it, at) }
                val end = fence?.let { source.indexOf(it, at + it.length) } ?: -1
                if (fence == null || end <= at + fence.length) {
                    val plain = fence?.length ?: 1
                    text.append(source, at, at + plain)
                    at += plain
                    continue
                }
                val start = text.length
                val inner = source.substring(at + fence.length, end)
                // What is in a code span is not read further: `*.tmp` is a name and no stress.
                if (fence == "`") text.append(inner) else read(inner, text, spans)
                spans +=
                    Span(
                        when (fence) {
                            "`" -> Kind.CODE
                            "**" -> Kind.NAME
                            else -> Kind.STRESSED
                        },
                        start,
                        text.length,
                    )
                at = end + fence.length
            }
        }
    }
}

/** What a page is made of. */
sealed interface HelpBlock {
    /** All its words, in the order they are read. */
    val words: List<HelpWords>

    data class Heading(
        val level: Int,
        val title: HelpWords,
    ) : HelpBlock {
        override val words get() = listOf(title)

        /** What a link to this part of the page ends in: `#two-panes`. */
        val anchor get() = anchorOf(title.text)
    }

    data class Paragraph(
        val text: HelpWords,
    ) : HelpBlock {
        override val words get() = listOf(text)
    }

    data class Points(
        val items: List<HelpWords>,
        val numbered: Boolean,
    ) : HelpBlock {
        override val words get() = items
    }

    data class Callout(
        val caution: Boolean,
        val text: HelpWords,
    ) : HelpBlock {
        override val words get() = listOf(text)
    }

    data class Table(
        val head: List<HelpWords>,
        val rows: List<List<HelpWords>>,
    ) : HelpBlock {
        override val words get() = head + rows.flatten()
    }

    companion object {
        private val GAPS = Regex("[^\\p{L}\\p{N}]+")
        private val NUMBER = Regex("\\d+\\. ")
        private val DIVIDER = Regex("[|:\\- ]+")

        fun anchorOf(title: String): String = title.lowercase().replace(GAPS, "-").trim('-')

        /** Reads the small part of Markdown the pages are written in. */
        fun of(markdown: String): List<HelpBlock> =
            markdown
                .split(Regex("\n\\s*\n"))
                .map { group -> group.lines().filter(String::isNotBlank) }
                .filter { it.isNotEmpty() }
                .map(::block)

        private fun block(lines: List<String>): HelpBlock {
            val first = lines.first()
            return when {
                first.startsWith("#") -> {
                    Heading(first.takeWhile { it == '#' }.length, HelpWords.of(first.trimStart('#').trim()))
                }

                first.startsWith("> ") -> {
                    val text = lines.joinToString(" ") { it.removePrefix(">").trim() }
                    Callout(text.startsWith(CAUTION), HelpWords.of(text.removePrefix(CAUTION).removePrefix(NOTE)))
                }

                first.startsWith("|") -> {
                    val rows = lines.filterNot(DIVIDER::matches).map(::cells)
                    Table(rows.first(), rows.drop(1))
                }

                first.startsWith("- ") -> {
                    Points(items(lines) { if (it.startsWith("- ")) 2 else 0 }, numbered = false)
                }

                NUMBER.matchesAt(first, 0) -> {
                    Points(items(lines) { NUMBER.matchAt(it, 0)?.value?.length ?: 0 }, numbered = true)
                }

                else -> {
                    Paragraph(HelpWords.of(lines.joinToString(" ", transform = String::trim)))
                }
            }
        }

        private fun cells(line: String) =
            line
                .trim()
                .removeSurrounding("|")
                .split('|')
                .map { HelpWords.of(it.trim()) }

        /** One item for each line that begins one; a line that does not goes on with the last. */
        private fun items(
            lines: List<String>,
            begins: (String) -> Int,
        ): List<HelpWords> {
            val items = mutableListOf<String>()
            for (line in lines) {
                val marker = begins(line)
                if (marker > 0) items += line.drop(marker).trim() else items[items.lastIndex] += " " + line.trim()
            }
            return items.map(HelpWords::of)
        }

        private const val CAUTION = "**Caution:** "
        private const val NOTE = "**Note:** "
    }
}
