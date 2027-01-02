package com.roadwaffle.ferry.ui.editor.color

/** What a piece of text is, and so how it is drawn. */
enum class Ink {
    TEXT,
    COMMENT,
    STRING,
    NUMBER,
    KEYWORD,
    TYPE,
    FUNCTION,
    PROPERTY,
    PUNCTUATION,
    HEADING,
    STRONG,
    EMPHASIS,
    LINK,
}

/**
 * Reads a file line by line. What one line leaves open, such as a comment, is the state the next begins with, so
 * after a keystroke only the lines from there on are read again, and only until they end as they did before.
 */
internal interface Lexer {
    fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState
}

/** What is open at the end of a line. Equal states color the next line alike. */
internal data class LineState(
    val open: Open = Open.NOTHING,
    /** What closes it: quotes, a word, or a fence. */
    val close: String = "",
    /** How deep comments stand in one another, or how far a block is indented. */
    val depth: Int = 0,
    /** Another language inside this one, and where it stands. */
    val inner: Language? = null,
    val innerState: LineState? = null,
)

internal enum class Open { NOTHING, BODY, COMMENT, STRING, TAG, VALUE, BLOCK, FENCE, FRONT, RAW, DECLARATION }

/** The inks of one line: each begins where the one before it ends. */
internal class Inks {
    var size = 0
        private set
    private var starts = IntArray(32)
    private var inks = arrayOfNulls<Ink>(32)

    fun start(index: Int) = starts[index]

    fun ink(index: Int): Ink = inks[index]!!

    fun clear() {
        size = 0
    }

    /** From [start] on the text has this ink. What comes later has to start later. */
    fun from(
        start: Int,
        ink: Ink,
    ) {
        if (size > 0 && starts[size - 1] == start) size--
        if (size > 0 && inks[size - 1] == ink) return
        if (size == starts.size) {
            starts = starts.copyOf(size * 2)
            inks = inks.copyOf(size * 2)
        }
        starts[size] = start
        inks[size++] = ink
    }

    fun add(
        start: Int,
        end: Int,
        ink: Ink,
    ) {
        if (end <= start) return
        from(start, ink)
        from(end, Ink.TEXT)
    }
}

/** The text of another language within a line, as if it were a line of its own. */
internal class Part(
    private val whole: CharSequence,
    private val from: Int,
    private val to: Int,
) : CharSequence {
    override val length get() = to - from

    override fun get(index: Int) = whole[from + index]

    override fun subSequence(
        startIndex: Int,
        endIndex: Int,
    ): CharSequence = whole.subSequence(from + startIndex, from + endIndex)

    override fun toString() = whole.subSequence(from, to).toString()
}

/** Reads a part of a line in another language, and puts its inks where they belong. */
internal fun Language.part(
    text: CharSequence,
    from: Int,
    to: Int,
    state: LineState,
    out: Inks,
): LineState {
    val own = lexer ?: return state
    val inks = Inks()
    val after = own.line(Part(text, from, to), state, inks)
    for (index in 0 until inks.size) {
        if (inks.start(index) <
            to - from
        ) {
            out.from(from + inks.start(index), inks.ink(index))
        }
    }
    out.from(to, Ink.TEXT)
    return after
}

internal fun Char.startsWord() = isLetter() || this == '_' || this == '$'

internal fun Char.isWord() = isLetterOrDigit() || this == '_' || this == '$'

internal fun CharSequence.wordEnd(from: Int): Int {
    var at = from
    while (at < length && this[at].isWord()) at++
    return at
}

internal fun CharSequence.blankEnd(from: Int): Int {
    var at = from
    while (at < length && (this[at] == ' ' || this[at] == '\t')) at++
    return at
}

internal fun CharSequence.has(
    at: Int,
    words: String,
) = startsWith(words, at)

/** Where a number that begins here ends: with its point, its exponent and the letters that say its kind. */
internal fun CharSequence.numberEnd(from: Int): Int {
    var at = from
    while (at < length) {
        val char = this[at]
        val sign = (char == '+' || char == '-') && at > from && this[at - 1] in "eEpP" && !has(from, "0x")
        val point = char == '.' && at + 1 < length && this[at + 1].isDigit()
        if (!char.isLetterOrDigit() && char != '_' && !sign && !point) break
        at++
    }
    return at
}

/** Just after the quotes that end a string, or -1 when this line does not end it. */
internal fun CharSequence.stringEnd(
    from: Int,
    close: String,
    escapes: Boolean = true,
): Int {
    var at = from
    while (at < length) {
        if (escapes && this[at] == '\\') {
            at += 2
            continue
        }
        if (has(at, close)) return at + close.length
        at++
    }
    return -1
}
