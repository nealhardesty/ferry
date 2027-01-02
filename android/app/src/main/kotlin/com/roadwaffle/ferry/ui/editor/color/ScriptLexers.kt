package com.roadwaffle.ferry.ui.editor.color

internal object PythonLexer : Lexer {
    private val keywords =
        setOf(
            "and",
            "as",
            "assert",
            "async",
            "await",
            "break",
            "case",
            "class",
            "continue",
            "def",
            "del",
            "elif",
            "else",
            "except",
            "finally",
            "for",
            "from",
            "global",
            "if",
            "import",
            "in",
            "is",
            "lambda",
            "match",
            "nonlocal",
            "not",
            "or",
            "pass",
            "raise",
            "return",
            "try",
            "while",
            "with",
            "yield",
            "True",
            "False",
            "None",
            "self",
            "cls",
        )
    private val types = setOf("int", "float", "str", "bytes", "bool", "list", "dict", "set", "tuple", "object", "type")

    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        if (state.open == Open.STRING) {
            at = text.stringEnd(0, state.close)
            out.add(0, if (at < 0) text.length else at, Ink.STRING)
            if (at < 0) return state
        }
        while (at < text.length) {
            val char = text[at]
            when {
                char == ' ' || char == '\t' -> {
                    at++
                }

                char == '#' -> {
                    out.add(at, text.length, Ink.COMMENT)
                    return LineState()
                }

                char == '"' || char == '\'' || isPrefixed(text, at) -> {
                    val quote = if (char == '"' || char == '\'') at else text.wordEnd(at)
                    val three = text[quote].toString().repeat(3)
                    val close = if (text.has(quote, three)) three else text[quote].toString()
                    val end = text.stringEnd(quote + close.length, close)
                    out.add(at, if (end < 0) text.length else end, Ink.STRING)
                    if (end < 0) return if (close.length == 3) LineState(Open.STRING, close) else LineState()
                    at = end
                }

                char.isDigit() -> {
                    val end = text.numberEnd(at)
                    out.add(at, end, Ink.NUMBER)
                    at = end
                }

                char == '@' && at == text.blankEnd(0) -> {
                    val end = text.wordEnd(at + 1)
                    out.add(at, end, Ink.KEYWORD)
                    at = end
                }

                char.startsWord() -> {
                    val end = text.wordEnd(at)
                    val word = text.subSequence(at, end).toString()
                    val member = at > 0 && text[at - 1] == '.'
                    out.add(
                        at,
                        end,
                        when {
                            word in keywords && !member -> Ink.KEYWORD
                            word in types && !member -> Ink.TYPE
                            text.has(text.blankEnd(end), "(") -> Ink.FUNCTION
                            word.first().isUpperCase() -> Ink.TYPE
                            member -> Ink.PROPERTY
                            else -> Ink.TEXT
                        },
                    )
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

    private fun isPrefixed(
        text: CharSequence,
        at: Int,
    ): Boolean {
        if (text[at] !in "rRbBfFuU") return false
        val end = text.wordEnd(at)
        return end - at <= 2 && end < text.length && text[end] in "\"'"
    }
}

internal object ShellLexer : Lexer {
    private val keywords =
        setOf(
            "if",
            "then",
            "else",
            "elif",
            "fi",
            "for",
            "in",
            "do",
            "done",
            "while",
            "until",
            "case",
            "esac",
            "function",
            "select",
            "return",
            "exit",
            "break",
            "continue",
            "local",
            "export",
            "readonly",
            "declare",
            "set",
            "unset",
            "shift",
            "source",
            "alias",
            "eval",
            "exec",
            "trap",
            "ifeq",
            "ifneq",
            "ifdef",
            "ifndef",
            "endif",
            "define",
            "endef",
            "include",
            "FROM",
            "RUN",
            "CMD",
            "COPY",
            "ADD",
            "ENV",
            "ARG",
            "WORKDIR",
            "ENTRYPOINT",
            "EXPOSE",
            "USER",
            "VOLUME",
            "LABEL",
        )

    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        var document: String? = null
        if (state.open == Open.BLOCK) {
            out.add(0, text.length, Ink.STRING)
            return if (text.trim().contentEquals(state.close)) LineState() else state
        }
        if (state.open == Open.STRING) {
            at = text.stringEnd(0, state.close, escapes = state.close == "\"")
            out.add(0, if (at < 0) text.length else at, Ink.STRING)
            if (at < 0) return state
        }
        // The first word of a command, so that a word like `for` among its arguments stays plain.
        var first = true
        while (at < text.length) {
            val char = text[at]
            when {
                char == ' ' || char == '\t' -> {
                    at++
                }

                char == '\\' -> {
                    at += 2
                }

                char == '#' && (at == 0 || text[at - 1].isWhitespace() || text[at - 1] == ';') -> {
                    out.add(at, text.length, Ink.COMMENT)
                    break
                }

                char == '"' || char == '\'' -> {
                    val end = text.stringEnd(at + 1, char.toString(), escapes = char == '"')
                    out.add(at, if (end < 0) text.length else end, Ink.STRING)
                    if (end < 0) return LineState(Open.STRING, char.toString())
                    at = end
                    first = false
                }

                char == '$' && at + 1 < text.length && text[at + 1] != '(' -> {
                    val braced = text[at + 1] == '{'
                    val close = if (braced) text.indexOf('}', at) else -1
                    val end =
                        when {
                            braced -> if (close < 0) text.length else close + 1
                            text[at + 1].startsWord() && text[at + 1] != '$' -> nameEnd(text, at + 1)
                            else -> at + 2
                        }
                    out.add(at, end, Ink.PROPERTY)
                    at = end
                    first = false
                }

                text.has(at, "<<") && !text.has(at, "<<<") -> {
                    var from = at + 2
                    if (text.has(from, "-")) from++
                    from = text.blankEnd(from)
                    val quoted = from < text.length && text[from] in "'\""
                    if (quoted) from++
                    val end = text.wordEnd(from)
                    if (end > from) document = text.subSequence(from, end).toString()
                    out.add(at, at + 2, Ink.PUNCTUATION)
                    out.add(from, end, Ink.STRING)
                    at = maxOf(end + if (quoted && end < text.length) 1 else 0, at + 2)
                }

                (char.startsWord() && char != '$') || char == '-' -> {
                    val end = if (char == '-') optionEnd(text, at) else nameEnd(text, at)
                    val word = text.subSequence(at, end).toString()
                    val ink =
                        when {
                            char == '-' -> Ink.TEXT
                            text.has(end, "=") || text.has(end, "+=") -> Ink.PROPERTY
                            word in keywords && (first || word == "in") -> Ink.KEYWORD
                            first || text.has(end, "()") -> Ink.FUNCTION
                            else -> Ink.TEXT
                        }
                    out.add(at, end, ink)
                    at = end
                    val goesOn = ink == Ink.KEYWORD && word in LEADS
                    if (ink == Ink.PROPERTY) at = valueEnd(text, at, out) else first = goesOn
                }

                char.isDigit() -> {
                    val end = text.numberEnd(at)
                    out.add(at, end, Ink.NUMBER)
                    at = end
                    first = false
                }

                else -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    first = char in "|&;(){}`!" || (first && char in "[")
                    at++
                }
            }
        }
        return document?.let { LineState(Open.BLOCK, it) } ?: LineState()
    }

    private val LEADS = setOf("if", "then", "else", "elif", "do", "while", "until", "exec", "eval")

    private fun nameEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from
        while (at < text.length && (text[at].isLetterOrDigit() || text[at] == '_' || text[at] == '-')) at++
        return at
    }

    private fun optionEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from + 1
        while (at < text.length && (text[at].isLetterOrDigit() || text[at] in "-_")) at++
        return at
    }

    /** What is given to a name, when it is a bare word. The command may still follow. */
    private fun valueEnd(
        text: CharSequence,
        from: Int,
        out: Inks,
    ): Int {
        var at = from
        while (at < text.length && text[at] in "+=") at++
        out.add(from, at, Ink.PUNCTUATION)
        while (at < text.length && !text[at].isWhitespace() && text[at] !in "\"'$`;&|()") at++
        return at
    }
}
