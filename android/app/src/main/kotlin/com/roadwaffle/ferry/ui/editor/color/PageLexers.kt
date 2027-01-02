package com.roadwaffle.ferry.ui.editor.color

/** HTML and everything else that is made of tags, with the scripts and styles in it. */
internal object HtmlLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        var now = state
        while (at < text.length || now.open == Open.BODY) {
            when (now.open) {
                Open.COMMENT, Open.DECLARATION -> {
                    val end = text.indexOf(now.close, at)
                    val to = if (end < 0) text.length else end + now.close.length
                    out.add(at, to, if (now.open == Open.COMMENT) Ink.COMMENT else Ink.STRING)
                    if (end < 0) return now
                    at = to
                    now = LineState()
                }

                Open.BODY -> {
                    val inner = now.inner ?: Language.PLAIN
                    val end = text.indexOf(now.close, at, ignoreCase = true)
                    val to = if (end < 0) text.length else end
                    val after = inner.part(text, at, to, now.innerState ?: LineState(), out)
                    if (end < 0) return now.copy(innerState = after)
                    at = to
                    now = LineState()
                }

                Open.TAG, Open.VALUE -> {
                    val (to, next) = tag(text, at, now, out)
                    at = to
                    now = next
                }

                else -> {
                    val (to, next) = content(text, at, out)
                    at = to
                    now = next
                }
            }
        }
        return now
    }

    private fun content(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Pair<Int, LineState> {
        if (text[at] == '&') {
            val end = text.indexOf(';', at)
            if (end in at + 2..at + 10 && (at + 1..<end).all { text[it].isLetterOrDigit() || text[it] == '#' }) {
                out.add(at, end + 1, Ink.NUMBER)
                return end + 1 to LineState()
            }
        }
        if (text[at] != '<') return at + 1 to LineState()
        if (text.has(at, "<!--")) return at to LineState(Open.COMMENT, "-->")
        if (text.has(at, "<![CDATA[")) return at to LineState(Open.DECLARATION, "]]>")
        var name = at + 1
        if (name < text.length && text[name] in "/?!") name++
        if (name >= text.length || !text[name].isLetter()) return at + 1 to LineState()
        val end = nameEnd(text, name)
        out.add(at, name, Ink.PUNCTUATION)
        out.add(name, end, Ink.KEYWORD)
        val isOpening = text[at + 1].isLetter()
        val tag = text.subSequence(name, end).toString().lowercase()
        return end to LineState(Open.TAG, if (isOpening && tag in INNER) tag else "")
    }

    private fun tag(
        text: CharSequence,
        from: Int,
        state: LineState,
        out: Inks,
    ): Pair<Int, LineState> {
        if (state.open == Open.VALUE) {
            val quote = if (state.depth == 1) '"' else '\''
            val end = text.indexOf(quote, from)
            out.add(from, if (end < 0) text.length else end + 1, Ink.STRING)
            return if (end < 0) text.length to state else end + 1 to LineState(Open.TAG, state.close)
        }
        val char = text[from]
        return when {
            char == '>' -> {
                out.add(from, from + 1, Ink.PUNCTUATION)
                val inner = INNER[state.close].takeIf { from == 0 || text[from - 1] != '/' }
                from + 1 to (inner?.let { LineState(Open.BODY, "</" + state.close, inner = it) } ?: LineState())
            }

            char == '"' || char == '\'' -> {
                out.add(from, from + 1, Ink.STRING)
                from + 1 to LineState(Open.VALUE, state.close, depth = if (char == '"') 1 else 2)
            }

            char.isWhitespace() -> {
                from + 1 to state
            }

            char in "=/?" -> {
                out.add(from, from + 1, Ink.PUNCTUATION)
                from + 1 to state
            }

            else -> {
                val end = maxOf(nameEnd(text, from), from + 1)
                val isValue = from > 0 && text[from - 1] == '='
                out.add(from, end, if (isValue) Ink.STRING else Ink.PROPERTY)
                end to state
            }
        }
    }

    private fun nameEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from
        while (at < text.length && !text[at].isWhitespace() && text[at] !in "=<>/?\"'") at++
        return at
    }

    private val INNER: Map<String, Language> get() = mapOf("script" to Language.JAVASCRIPT, "style" to Language.CSS)
}

internal object CssLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        // How many braces are open, and whether what is read is the value after a colon.
        var depth = state.depth
        var value = state.close == VALUE
        var comment = state.open == Open.COMMENT

        fun now(open: Open) = LineState(open, if (value) VALUE else "", depth)
        while (at < text.length) {
            val char = text[at]
            when {
                comment -> {
                    val end = text.indexOf("*/", at)
                    out.add(at, if (end < 0) text.length else end + 2, Ink.COMMENT)
                    if (end < 0) return now(Open.COMMENT)
                    comment = false
                    at = end + 2
                }

                char.isWhitespace() -> {
                    at++
                }

                text.has(at, "/*") -> {
                    out.add(at, at + 2, Ink.COMMENT)
                    at += 2
                    comment = true
                }

                text.has(at, "//") && (at == 0 || text[at - 1] != ':') -> {
                    out.add(at, text.length, Ink.COMMENT)
                    return now(Open.NOTHING)
                }

                char == '"' || char == '\'' -> {
                    val end = text.stringEnd(at + 1, char.toString()).let { if (it < 0) text.length else it }
                    out.add(at, end, Ink.STRING)
                    at = end
                }

                char == '@' || char == '$' || text.has(at, "--") -> {
                    val end = nameEnd(text, at + 1)
                    out.add(at, end, if (char == '@') Ink.KEYWORD else Ink.PROPERTY)
                    at = end
                }

                char == '#' && value -> {
                    val end = nameEnd(text, at + 1)
                    out.add(at, end, Ink.NUMBER)
                    at = end
                }

                (char == '.' || char == '#') && !value && at + 1 < text.length && !text[at + 1].isDigit() -> {
                    val end = nameEnd(text, at + 1)
                    out.add(at, end, Ink.TYPE)
                    at = end
                }

                char.isDigit() || (char in ".-" && at + 1 < text.length && text[at + 1].isDigit()) -> {
                    var end = text.numberEnd(at + 1)
                    if (text.has(end, "%")) end++
                    out.add(at, end, Ink.NUMBER)
                    at = end
                }

                char.isLetter() || char == '-' -> {
                    val end = maxOf(nameEnd(text, at), at + 1)
                    val next = text.blankEnd(end)
                    val isProperty = !value && depth > 0 && text.has(next, ":") && !isSelector(text, next)
                    out.add(
                        at,
                        end,
                        when {
                            text.has(end, "(") -> Ink.FUNCTION
                            isProperty -> Ink.PROPERTY
                            value -> Ink.TEXT
                            else -> Ink.KEYWORD
                        },
                    )
                    at = end
                    if (isProperty) {
                        out.add(next, next + 1, Ink.PUNCTUATION)
                        at = next + 1
                        value = true
                    }
                }

                else -> {
                    when (char) {
                        '{' -> depth++
                        '}' -> depth = maxOf(0, depth - 1)
                    }
                    if (char in "{};") value = false
                    // A name of one's own, `--name:` or `$name:`, has a value too.
                    if (char == ':' && at > 0 && isOwnName(text, at)) value = true
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }
            }
        }
        return now(Open.NOTHING)
    }

    private const val VALUE = "value"

    /** `a:hover {` inside a block is a rule in a rule, not a property. */
    private fun isSelector(
        text: CharSequence,
        colon: Int,
    ): Boolean {
        val brace = text.indexOf('{', colon)
        val end = text.indexOf(';', colon)
        return brace >= 0 && (end < 0 || brace < end)
    }

    private fun isOwnName(
        text: CharSequence,
        colon: Int,
    ): Boolean {
        var at = colon - 1
        while (at >= 0 && (text[at].isLetterOrDigit() || text[at] in "-_")) at--
        return text.has(at + 1, "--") || (at >= 0 && text[at] in "$@")
    }

    private fun nameEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from
        while (at < text.length && (text[at].isLetterOrDigit() || text[at] in "-_")) at++
        return at
    }
}

internal object MarkdownLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        val begin = text.blankEnd(0)
        if (state.open == Open.FRONT) {
            if (text.trim().let { it.contentEquals("---") || it.contentEquals("...") }) {
                out.add(0, text.length, Ink.PUNCTUATION)
                return LineState(Open.BODY)
            }
            return state.copy(
                innerState = Language.YAML.part(text, 0, text.length, state.innerState ?: LineState(), out),
            )
        }
        if (state.open == Open.FENCE) {
            val end = fence(text, begin)
            if (end != null && end.startsWith(state.close) && text.blankEnd(begin + end.length) == text.length) {
                out.add(0, text.length, Ink.PUNCTUATION)
                return LineState(Open.BODY)
            }
            val inner = state.inner
            if (inner == null) out.add(0, text.length, Ink.STRING)
            return state.copy(
                innerState = inner?.part(text, 0, text.length, state.innerState ?: LineState(), out),
            )
        }
        // Only the very first line of a file can begin its head.
        if (state.open == Open.NOTHING && text.trim().contentEquals("---")) {
            out.add(0, text.length, Ink.PUNCTUATION)
            return LineState(Open.FRONT)
        }
        val body = LineState(Open.BODY)
        if (begin == text.length) return body
        fence(text, begin)?.let { close ->
            val from = begin + close.length
            out.add(begin, from, Ink.PUNCTUATION)
            out.add(from, text.length, Ink.TYPE)
            val name = text.subSequence(from, text.length).trim().takeWhile { it.isLetterOrDigit() || it in "+#-" }
            return LineState(Open.FENCE, close, inner = Language.named(name.toString()))
        }
        val marks = (begin until text.length).takeWhile { text[it] == '#' }.size
        if (marks in 1..6 && (begin + marks == text.length || text[begin + marks] == ' ')) {
            out.add(begin, text.length, Ink.HEADING)
            return body
        }
        var at = begin
        while (at < text.length && text[at] == '>') {
            out.add(at, at + 1, Ink.PUNCTUATION)
            at = text.blankEnd(at + 1)
        }
        val item = ITEM.matchAt(text, at)
        if (item != null) {
            out.add(at, at + item.value.trimEnd().length, Ink.KEYWORD)
            at += item.value.length
        } else if (RULE.matches(text)) {
            out.add(at, text.length, Ink.PUNCTUATION)
            return body
        }
        words(text, at, out)
        return body
    }

    private val ITEM = Regex("([-*+]|\\d{1,9}[.)])( +\\[[ xX]])?( +|$)")
    private val RULE = Regex(" {0,3}([-*_=])\\s*(\\1\\s*)+")

    private fun fence(
        text: CharSequence,
        at: Int,
    ): String? {
        val mark = text.getOrNull(at)?.takeIf { it == '`' || it == '~' } ?: return null
        var end = at
        while (end < text.length && text[end] == mark) end++
        // Three backticks around words in a line are no fence.
        if (end - at < 3 || (mark == '`' && text.indexOf('`', end) >= 0)) return null
        return mark.toString().repeat(end - at)
    }

    private fun words(
        text: CharSequence,
        from: Int,
        out: Inks,
    ) {
        var at = from
        while (at < text.length) {
            val char = text[at]
            val end =
                when (char) {
                    '\\' -> at + 2
                    '`' -> code(text, at, out)
                    '*', '_' -> emphasis(text, at, out)
                    '[', '!' -> link(text, at, out)
                    '<' -> address(text, at, out)
                    'h' -> if (bare(text, at)) bareEnd(text, at, out) else at + 1
                    else -> at + 1
                }
            at = maxOf(end, at + 1)
        }
    }

    private fun code(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Int {
        var from = at
        while (from < text.length && text[from] == '`') from++
        val close = text.indexOf("`".repeat(from - at), from)
        if (close < 0) return from
        out.add(at, close + from - at, Ink.STRING)
        return close + from - at
    }

    private fun emphasis(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Int {
        val mark = text[at]
        val count = if (text.has(at, "$mark$mark")) 2 else 1
        val from = at + count
        // `snake_case` and ` * ` are neither.
        if (from >= text.length || text[from].isWhitespace()) return from
        if (mark == '_' && at > 0 && text[at - 1].isLetterOrDigit()) return from
        val marks = mark.toString().repeat(count)
        var end = text.indexOf(marks, from)
        while (end > 0 && (text[end - 1].isWhitespace() || (count == 1 && text.has(end + 1, "$mark")))) {
            end = text.indexOf(marks, end + if (count == 1) 2 else 1)
        }
        if (end <= from) return from
        out.add(at, end + count, if (count == 2) Ink.STRONG else Ink.EMPHASIS)
        return end + count
    }

    private fun link(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Int {
        val open = if (text[at] == '!') at + 1 else at
        if (!text.has(open, "[")) return at + 1
        val close = text.indexOf(']', open)
        if (close < 0 || close + 1 >= text.length) return open + 1
        val after = text[close + 1]
        val end =
            when (after) {
                '(' -> text.indexOf(')', close)
                '[' -> text.indexOf(']', close + 1)
                ':' -> text.length - 1
                else -> -1
            }
        if (end < 0) return open + 1
        out.add(at, end + 1, Ink.LINK)
        return end + 1
    }

    private fun address(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Int {
        val end = text.indexOf('>', at)
        if (end < 0) return at + 1
        val isAddress = bare(text, at + 1) || text.has(at + 1, "mailto:")
        if (isAddress) {
            out.add(at, end + 1, Ink.LINK)
        } else if (at + 1 < text.length && (text[at + 1].isLetter() || text[at + 1] in "/!")) {
            Language.HTML.part(text, at, end + 1, LineState(), out)
        } else {
            return at + 1
        }
        return end + 1
    }

    private fun bare(
        text: CharSequence,
        at: Int,
    ) = text.has(at, "https://") || text.has(at, "http://")

    private fun bareEnd(
        text: CharSequence,
        at: Int,
        out: Inks,
    ): Int {
        var end = at
        while (end < text.length && !text[end].isWhitespace() && text[end] !in "<>)]\"") end++
        while (end > at && text[end - 1] in ".,;:!?") end--
        out.add(at, end, Ink.LINK)
        return end
    }
}
