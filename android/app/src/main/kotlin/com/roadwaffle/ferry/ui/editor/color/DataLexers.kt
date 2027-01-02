package com.roadwaffle.ferry.ui.editor.color

private val CONSTANTS = setOf("true", "false", "null", "yes", "no", "on", "off", "~")

internal object JsonLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        if (state.open == Open.COMMENT) {
            val end = text.indexOf("*/")
            out.add(0, if (end < 0) text.length else end + 2, Ink.COMMENT)
            if (end < 0) return state
            at = end + 2
        }
        while (at < text.length) {
            val char = text[at]
            when {
                char.isWhitespace() -> {
                    at++
                }

                char == '"' -> {
                    val end = text.stringEnd(at + 1, "\"").let { if (it < 0) text.length else it }
                    val isKey = text.has(text.blankEnd(end), ":")
                    out.add(at, end, if (isKey) Ink.PROPERTY else Ink.STRING)
                    at = end
                }

                text.has(at, "//") -> {
                    out.add(at, text.length, Ink.COMMENT)
                    return LineState()
                }

                text.has(at, "/*") -> {
                    val end = text.indexOf("*/", at + 2)
                    out.add(at, if (end < 0) text.length else end + 2, Ink.COMMENT)
                    if (end < 0) return LineState(Open.COMMENT)
                    at = end + 2
                }

                char.isDigit() || (char == '-' && at + 1 < text.length && text[at + 1].isDigit()) -> {
                    val end = text.numberEnd(at + 1)
                    out.add(at, end, Ink.NUMBER)
                    at = end
                }

                char.isLetter() -> {
                    val end = text.wordEnd(at)
                    val word = text.subSequence(at, end).toString()
                    out.add(at, end, if (word in CONSTANTS) Ink.KEYWORD else Ink.TEXT)
                    at = end
                }

                else -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }
            }
        }
        return LineState()
    }
}

/** The value of a setting: a number, a word with a meaning, or plain text. */
private fun CharSequence.valueInk(
    from: Int,
    to: Int,
): Ink {
    val word = subSequence(from, to).trim().toString()
    return when {
        word.lowercase() in CONSTANTS -> Ink.KEYWORD
        word.isNotEmpty() && NUMBER.matches(word) -> Ink.NUMBER
        else -> Ink.TEXT
    }
}

private val NUMBER =
    Regex("[-+]?(0[xob][0-9a-fA-F_]+|[0-9][0-9_]*(\\.[0-9_]+)?([eE][-+]?[0-9]+)?|\\.(inf|nan)|[0-9][0-9:TZ.+\\- ]*)")

internal object YamlLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        val begin = text.blankEnd(0)
        if (state.open == Open.BLOCK && (begin == text.length || begin > state.depth)) {
            out.add(begin, text.length, Ink.STRING)
            return state
        }
        var at = begin
        if (state.open == Open.STRING) {
            at = text.stringEnd(0, state.close, escapes = state.close == "\"")
            out.add(0, if (at < 0) text.length else at, Ink.STRING)
            if (at < 0) return state
        }
        if (begin == 0 && (text.has(0, "---") || text.has(0, "..."))) {
            out.add(0, 3, Ink.PUNCTUATION)
            at = 3
        }
        var indent = begin
        while (at < text.length) {
            val char = text[at]
            val alone = at == 0 || text[at - 1].isWhitespace()
            when {
                char == ' ' || char == '\t' -> {
                    at++
                }

                char == '#' && alone -> {
                    out.add(at, text.length, Ink.COMMENT)
                    return LineState()
                }

                (char == '-' || char == '?') && (at + 1 == text.length || text[at + 1] == ' ') -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }

                char == '"' || char == '\'' -> {
                    val end = text.stringEnd(at + 1, char.toString(), escapes = char == '"')
                    val to = if (end < 0) text.length else end
                    out.add(at, to, if (isKey(text, to)) Ink.PROPERTY else Ink.STRING)
                    if (end < 0) return LineState(Open.STRING, char.toString())
                    at = end
                }

                (char == '|' || char == '>') && BLOCK.matches(text.subSequence(at, text.length)) -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    val comment = text.indexOf('#', at)
                    if (comment >= 0) out.add(comment, text.length, Ink.COMMENT)
                    return LineState(Open.BLOCK, depth = indent)
                }

                char in "[]{},:" -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }

                char in "&*!" -> {
                    val end = plainEnd(text, at).let { to -> text.indexOf(' ', at).takeIf { it in at..<to } ?: to }
                    out.add(at, end, Ink.TYPE)
                    at = maxOf(end, at + 1)
                }

                else -> {
                    val end = maxOf(plainEnd(text, at), at + 1)
                    if (isKey(text, end)) {
                        out.add(at, end, Ink.PROPERTY)
                        indent = begin
                    } else {
                        out.add(at, end, text.valueInk(at, end).let { if (it == Ink.TEXT) Ink.STRING else it })
                    }
                    at = end
                }
            }
        }
        return LineState()
    }

    private val BLOCK = Regex("[|>][-+0-9]*\\s*(#.*)?")

    private fun isKey(
        text: CharSequence,
        end: Int,
    ): Boolean {
        val at = text.blankEnd(end)
        return text.has(at, ":") && (at + 1 == text.length || text[at + 1].isWhitespace())
    }

    private fun plainEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from
        while (at < text.length) {
            val char = text[at]
            if (char == ':' && (at + 1 == text.length || text[at + 1].isWhitespace())) break
            if (char == '#' && at > 0 && text[at - 1].isWhitespace()) break
            if (char in ",]}") break
            at++
        }
        while (at > from && text[at - 1].isWhitespace()) at--
        return at
    }
}

/** TOML, and the settings files that look like it. */
internal object TomlLexer : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = text.blankEnd(0)
        if (state.open == Open.STRING || state.open == Open.RAW) {
            at = text.stringEnd(0, state.close, escapes = state.open == Open.STRING)
            out.add(0, if (at < 0) text.length else at, Ink.STRING)
            if (at < 0) return state
        } else if (state.open == Open.NOTHING && at < text.length) {
            if (text[at] == '#' || text[at] == ';' || text[at] == '!' || text.has(at, "//")) {
                out.add(at, text.length, Ink.COMMENT)
                return state
            }
            if (text[at] == '[') {
                val end = text.lastIndexOf(']').let { if (it < at) text.length else it + 1 }
                out.add(at, end, Ink.TYPE)
                val comment = text.indexOf('#', end)
                if (comment >= 0) out.add(comment, text.length, Ink.COMMENT)
                return state
            }
            val gives = text.indexOfFirst { it == '=' || it == ':' }
            if (gives > at) {
                var end = gives
                while (end > at && text[end - 1].isWhitespace()) end--
                out.add(at, end, Ink.PROPERTY)
                out.add(gives, gives + 1, Ink.PUNCTUATION)
                at = gives + 1
            }
        }
        // A list may go on over the lines: what is in it is no key.
        var depth = if (state.open == Open.VALUE) state.depth else 0
        while (at < text.length) {
            val char = text[at]
            when {
                char == ' ' || char == '\t' -> {
                    at++
                }

                (char == '#' || char == ';') && (at == 0 || text[at - 1].isWhitespace()) -> {
                    out.add(at, text.length, Ink.COMMENT)
                    break
                }

                char == '"' || char == '\'' -> {
                    val three = char.toString().repeat(3)
                    val close = if (text.has(at, three)) three else char.toString()
                    val end = text.stringEnd(at + close.length, close, escapes = char == '"')
                    out.add(at, if (end < 0) text.length else end, Ink.STRING)
                    if (end < 0) {
                        if (close.length == 1) return LineState()
                        return LineState(if (char == '"') Open.STRING else Open.RAW, close)
                    }
                    at = end
                }

                char in "[]{},=" -> {
                    if (char == '[') depth++
                    if (char == ']') depth = maxOf(0, depth - 1)
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }

                else -> {
                    var end = at
                    while (end < text.length && !text[end].isWhitespace() && text[end] !in "[]{},=\"'") end++
                    val isKey = text.has(text.blankEnd(end), "=")
                    out.add(at, end, if (isKey) Ink.PROPERTY else text.valueInk(at, end))
                    at = end
                }
            }
        }
        return if (depth > 0) LineState(Open.VALUE, depth = depth) else LineState()
    }
}
