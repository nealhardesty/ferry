package com.roadwaffle.ferry.words

/**
 * What somebody wrote on GitHub, read for its emphasis, code and links; every line stays a line. Headings, tables
 * and pictures are read on GitHub. Nothing here is loaded: a picture is only named.
 */
internal class GitText private constructor(
    val text: String,
    val spans: List<Span>,
) {
    enum class Kind { STRONG, STRESSED, STRUCK, CODE, LINK }

    data class Span(
        val kind: Kind,
        val start: Int,
        val end: Int,
        /** Where a link leads: always a page on the web. */
        val to: String? = null,
    )

    private class Reader(
        private val source: String,
    ) {
        val text = StringBuilder()
        val spans = mutableListOf<Span>()

        fun read(
            from: Int,
            to: Int,
            links: Boolean = true,
        ) {
            var at = from
            while (at <
                to
            ) {
                at = escaped(at, to) ?: code(at, to) ?: link(at, to, links) ?: marked(at, to, links) ?: plain(at)
            }
        }

        private fun plain(at: Int): Int {
            text.append(source[at])
            return at + 1
        }

        private fun escaped(
            at: Int,
            to: Int,
        ): Int? {
            if (source[at] != '\\' || at + 1 >= to || source[at + 1] !in PUNCTUATION) return null
            text.append(source[at + 1])
            return at + 2
        }

        /** What is in code is not read further. */
        private fun code(
            at: Int,
            to: Int,
        ): Int? {
            if (source[at] != '`') return null
            var fence = 0
            while (at + fence < to && source[at + fence] == '`') fence++
            val end = source.indexOf("`".repeat(fence), at + fence)
            if (end < 0 || end + fence > to) {
                text.append(source, at, at + fence)
                return at + fence
            }
            val start = text.length
            text.append(source.substring(at + fence, end).trim('\n'))
            spans += Span(Kind.CODE, start, text.length)
            return end + fence
        }

        private fun link(
            at: Int,
            to: Int,
            links: Boolean,
        ): Int? {
            val found =
                when (source[at]) {
                    '!' -> PICTURE.matchAt(source, at)
                    '[' -> LINK.matchAt(source, at)
                    '<' -> ANGLED.matchAt(source, at)
                    'h' -> if (at > 0 && source[at - 1].isLetterOrDigit()) null else BARE.matchAt(source, at)
                    else -> null
                }?.takeIf { it.range.last < to } ?: return null
            val start = text.length
            when (source[at]) {
                '!' -> {
                    text.append(found.groupValues[1])
                    return found.range.last + 1
                }

                '[' -> {
                    read(at + 1, at + 1 + found.groupValues[1].length, links = false)
                }

                '<' -> {
                    text.append(found.groupValues[1])
                }

                else -> {
                    text.append(found.value.trimEnd(*AFTER))
                }
            }
            val isBare = source[at] == 'h'
            val address = if (isBare) found.value.trimEnd(*AFTER) else found.groupValues.last()
            if (links && WEB.matchesAt(address, 0)) spans += Span(Kind.LINK, start, text.length, address)
            return if (isBare) at + address.length else found.range.last + 1
        }

        private fun marked(
            at: Int,
            to: Int,
            links: Boolean,
        ): Int? {
            val (fence, kind) = FENCES.firstOrNull { source.startsWith(it.first, at) } ?: return null
            val begins = at + fence.length
            val inWord = fence[0] == '_' && at > 0 && source[at - 1].isLetterOrDigit()
            // "2 * 3 * 4" and snake_case are no emphasis: a mark holds on to the word it stands at.
            if (inWord || begins >= to || source[begins].isWhitespace()) return skip(at, fence)
            var end = source.indexOf(fence, begins + 1)
            while (end >= 0 && end + fence.length <= to) {
                val after = source.getOrNull(end + fence.length)
                val closes =
                    !source[end - 1].isWhitespace() && after != fence[0] &&
                        !(fence[0] == '_' && after?.isLetterOrDigit() == true)
                if (closes) break
                end = source.indexOf(fence, end + 1)
            }
            // Only within its paragraph.
            if (end < 0 || end + fence.length > to || "\n\n" in source.substring(begins, end)) return skip(at, fence)
            val start = text.length
            read(begins, end, links)
            spans += Span(kind, start, text.length)
            return end + fence.length
        }

        private fun skip(
            at: Int,
            fence: String,
        ): Int {
            text.append(fence)
            return at + fence.length
        }
    }

    companion object {
        private val PICTURE = Regex("""!\[([^\]\n]*)]\([^)\s]*(?:\s+"[^"]*")?\)""")
        private val LINK = Regex("""\[([^\[\]]+)]\((\S+?)(?:\s+"[^"]*")?\)""")
        private val ANGLED = Regex("""<(https?://[^>\s]+)>""")
        private val BARE = Regex("""https?://[^\s<>"`]+""")
        private val WEB = Regex("https?://", RegexOption.IGNORE_CASE)
        private val COMMENT = Regex("<!--.*?-->", RegexOption.DOT_MATCHES_ALL)
        private val AFTER = charArrayOf('.', ',', ';', ':', '!', '?', ')', ']', '*', '_', '\'')
        private const val PUNCTUATION = "\\`*_{}[]()#+-.!~<>|"

        private val FENCES =
            listOf(
                "**" to Kind.STRONG,
                "__" to Kind.STRONG,
                "~~" to Kind.STRUCK,
                "*" to Kind.STRESSED,
                "_" to Kind.STRESSED,
            )

        fun of(source: String): GitText {
            // What the writer hid is no part of what was written.
            val shown = source.replace("\r\n", "\n").replace(COMMENT, "").trim()
            val reader = Reader(shown)
            reader.read(0, shown.length)
            return GitText(reader.text.toString(), reader.spans)
        }
    }
}
