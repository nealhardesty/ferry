package com.roadwaffle.ferry.ui.viewers

/**
 * Markdown to HTML. The core is to do this for both platforms (SPEC §22.1, ARCHITECTURE §9.7) and does not yet;
 * until then this is the iPhone app's `MarkdownHTML`, rule for rule, so that a page looks the same on both.
 * All text is escaped, so nothing in a file can become markup or a script.
 */
object MarkdownPage {
    fun page(
        markdown: String,
        title: String,
    ): String =
        """
        |<!doctype html>
        |<html>
        |<head>
        |<meta charset="utf-8">
        |<meta name="viewport" content="width=device-width, initial-scale=1">
        |<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:">
        |<title>${escape(title)}</title>
        |<style>
        |:root { color-scheme: light dark; }
        |body { font: 1em/1.5 sans-serif; margin: 1.2em; overflow-wrap: break-word; }
        |h1, h2, h3, h4 { line-height: 1.2; margin: 1.2em 0 0.4em; }
        |code, pre { font-family: monospace; font-size: 0.9em; }
        |code { background: rgba(127, 127, 127, 0.16); padding: 0.1em 0.3em; border-radius: 4px; }
        |pre { background: rgba(127, 127, 127, 0.12); padding: 0.9em; border-radius: 10px; overflow-x: auto; }
        |pre code { background: none; padding: 0; }
        |blockquote { margin: 0.8em 0; padding: 0.1em 1em; border-left: 3px solid rgba(127, 127, 127, 0.5); opacity: 0.85; }
        |hr { border: none; border-top: 1px solid rgba(127, 127, 127, 0.4); margin: 1.5em 0; }
        |</style>
        |</head>
        |<body>
        |
        """.trimMargin() + body(markdown) + "\n</body>\n</html>\n"

    fun escape(text: String): String =
        text
            .replace("&", "&amp;")
            .replace("<", "&lt;")
            .replace(">", "&gt;")
            .replace("\"", "&quot;")

    /** Headings, lists, quotes, fenced code, rules and paragraphs. */
    fun body(markdown: String): String {
        val out = Blocks()
        var fence: MutableList<String>? = null
        for (raw in markdown.replace("\r\n", "\n").split("\n")) {
            val line = raw.trim(' ', '\t')
            val open = fence
            if (open != null) {
                if (line.startsWith("```")) {
                    out.code(open)
                    fence = null
                } else {
                    open += raw
                }
            } else if (line.startsWith("```")) {
                out.end()
                fence = mutableListOf()
            } else {
                out.line(line)
            }
        }
        fence?.let(out::code)
        out.end()
        return out.all.joinToString("\n")
    }

    /** Emphasis, code and links in a line. It is escaped first: only the tags written here can appear. */
    fun inline(text: String): String = marks.fold(escape(text)) { html, (mark, tag) -> mark.replace(html, tag) }

    // Only http, https and mailto links become links.
    private val marks =
        listOf(
            Regex("`([^`]+)`") to "<code>$1</code>",
            Regex("\\*\\*([^*]+)\\*\\*") to "<strong>$1</strong>",
            Regex("(?<![*\\w])\\*([^*]+)\\*(?![*\\w])") to "<em>$1</em>",
            Regex("(?<![_\\w])_([^_]+)_(?![_\\w])") to "<em>$1</em>",
            Regex("\\[([^\\]]+)\\]\\(((?:https?://|mailto:)[^)\\s]+)\\)") to "<a href=\"$2\">$1</a>",
        )
    private val heading = Regex("(#{1,6}) (.*)")
    private val point = Regex("[-*+] (.*)")
    private val number = Regex("\\d+\\. (.*)")
    private val rule = Regex("(?:- *){3,}|(?:\\* *){3,}")

    private class Blocks {
        val all = mutableListOf<String>()
        private val paragraph = mutableListOf<String>()
        private val quote = mutableListOf<String>()
        private val items = mutableListOf<String>()
        private var list = ""

        fun code(lines: List<String>) {
            all += "<pre><code>" + escape(lines.joinToString("\n")) + "</code></pre>"
        }

        fun line(line: String) {
            if (line.isEmpty()) return end()
            heading.matchEntire(line)?.let {
                val (hashes, text) = it.destructured
                end()
                all += "<h${hashes.length}>${inline(text)}</h${hashes.length}>"
                return
            }
            if (rule.matches(line)) {
                end()
                all += "<hr>"
                return
            }
            if (line.startsWith(">")) {
                endParagraph()
                endList()
                quote += line.drop(1).trim()
                return
            }
            val tag = if (point.matches(line)) "ul" else "ol"
            val item = point.matchEntire(line) ?: number.matchEntire(line)
            endQuote()
            if (item == null) {
                endList()
                paragraph += line
                return
            }
            endParagraph()
            if (list != tag) endList()
            list = tag
            items += item.groupValues[1]
        }

        fun end() {
            endParagraph()
            endList()
            endQuote()
        }

        private fun endParagraph() {
            if (paragraph.isNotEmpty()) all += "<p>" + inline(paragraph.joinToString(" ")) + "</p>"
            paragraph.clear()
        }

        private fun endQuote() {
            if (quote.isNotEmpty()) all += "<blockquote><p>" + inline(quote.joinToString(" ")) + "</p></blockquote>"
            quote.clear()
        }

        private fun endList() {
            if (items.isNotEmpty()) all += items.joinToString("", "<$list>", "</$list>") { "<li>${inline(it)}</li>" }
            items.clear()
        }
    }
}
