package com.roadwaffle.ferry.ui.editor

/** What one key does to the text around it: pairs, and the indent of a new line (SPEC §22.2). */
internal object Typing {
    const val INDENT = "    "
    private const val OPENS = "([{"
    private const val CLOSES = ")]}"
    private const val QUOTE = '"'

    /** Languages whose letters are put together from several keys, which only a keyboard that composes can do. */
    private val COMPOSED =
        ("zh ja ko vi yue wuu nan hak hi bn as ta te kn ml mr gu pa or ne si sa ks sd ur th lo km my am ti bo dz")
            .split(' ')
            .toSet()

    fun isComposed(language: String): Boolean = language.lowercase().split('-', '_').first() in COMPOSED

    /** What a typed text becomes. */
    sealed interface Key {
        /** As it was typed. */
        data object Plain : Key

        /** The cursor only steps over what is there already. */
        data object StepOver : Key

        /** With its other half behind the cursor, or round what is selected. */
        data class Pair(
            val open: String,
            val close: String,
        ) : Key
    }

    fun key(
        typed: CharSequence,
        before: Char?,
        after: Char?,
        selected: Boolean,
    ): Key {
        val char = typed.singleOrNull() ?: return Key.Plain
        val at = OPENS.indexOf(char)
        return when {
            char == QUOTE && selected -> {
                Key.Pair("\"", "\"")
            }

            char == QUOTE -> {
                val inWord = { it: Char? -> it != null && (it.isLetterOrDigit() || it == QUOTE || it == '\\') }
                when {
                    after == QUOTE && before != '\\' -> Key.StepOver
                    inWord(before) || inWord(after) -> Key.Plain
                    else -> Key.Pair("\"", "\"")
                }
            }

            at >= 0 -> {
                val isFree = after == null || after.isWhitespace() || after in CLOSES || after in ",;:"
                if (selected || isFree) Key.Pair(char.toString(), CLOSES[at].toString()) else Key.Plain
            }

            char in CLOSES && after == char && !selected -> {
                Key.StepOver
            }

            else -> {
                Key.Plain
            }
        }
    }

    /** Whether Delete takes both halves of a pair that has nothing in it. */
    fun isEmptyPair(
        before: Char?,
        after: Char?,
    ): Boolean {
        if (before == null || after == null) return false
        val at = OPENS.indexOf(before)
        return if (at >= 0) after == CLOSES[at] else before == QUOTE && after == QUOTE
    }

    /** What Return writes, and how far the cursor then stands before the end of it. */
    data class NewLine(
        val text: String,
        val back: Int,
    )

    /** A new line begins where the one before began, and one step further after an opening bracket. */
    fun newLine(
        /** The line as far as the cursor. */
        line: CharSequence,
        after: Char?,
    ): NewLine {
        val indent = line.takeWhile { it == ' ' || it == '\t' }.toString()
        val last = line.trimEnd().lastOrNull()
        val at = if (last == null) -1 else OPENS.indexOf(last)
        if (at < 0) return NewLine("\n$indent", 0)
        val inside = "\n" + indent + stepOf(indent)
        return if (after == CLOSES[at]) NewLine("$inside\n$indent", indent.length + 1) else NewLine(inside, 0)
    }

    /** A file that is indented with tabs goes on with them. */
    private fun stepOf(indent: CharSequence) = if (indent.startsWith('\t')) "\t" else INDENT

    /** What goes before a line that is indented by one step. */
    fun step(line: CharSequence): String = stepOf(line)

    /** How many characters go from the start of a line that is taken back by one step. */
    fun outdent(line: CharSequence): Int =
        if (line.startsWith('\t')) 1 else line.take(INDENT.length).takeWhile { it == ' ' }.length
}

/** The bracket that belongs to the one at the cursor. */
internal object BracketMatch {
    private const val OPENS = "([{"
    private const val CLOSES = ")]}"

    /** No further than this: the cursor is not to wait for a whole file. */
    const val REACH = 50_000

    /** The places of both, the one before the cursor first looked at, and then the one after it. */
    fun at(
        text: CharSequence,
        cursor: Int,
    ): Pair<Int, Int>? = from(text, cursor - 1) ?: from(text, cursor)

    private fun from(
        text: CharSequence,
        at: Int,
    ): Pair<Int, Int>? {
        if (at !in text.indices) return null
        val one = text[at]
        val opens = OPENS.indexOf(one)
        val closes = CLOSES.indexOf(one)
        if (opens < 0 && closes < 0) return null
        val step = if (opens >= 0) 1 else -1
        val other = if (opens >= 0) CLOSES[opens] else OPENS[closes]
        var depth = 0
        var index = at
        repeat(REACH) {
            index += step
            if (index !in text.indices) return null
            when (text[index]) {
                one -> depth++
                other -> if (depth-- == 0) return if (step > 0) at to index else index to at
            }
        }
        return null
    }
}
