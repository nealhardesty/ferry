package com.roadwaffle.ferry.ui.editor.color

/** The languages that are written alike: with braces, `//`, and strings in quotes. */
internal class CodeLexer(
    private val keywords: Set<String>,
    /** Words that name a type though they begin small. */
    private val types: Set<String> = emptySet(),
    /** Whether one comment can stand in another. */
    private val nests: Boolean = false,
    /** Quotes of strings that may go on over the lines. */
    private val long: List<String> = emptyList(),
    /** Quotes of strings in which a backslash means itself. */
    private val raw: List<String> = emptyList(),
    /** Two kinds of quotes for the same strings. */
    private val twoQuotes: Boolean = false,
    /** A single quote begins a letter, or the name of a lifetime. */
    private val lifetimes: Boolean = false,
    /** `r#"…"#` or `#"…"#`. */
    private val fenced: Boolean = false,
    /** A line that begins with `#` speaks to the compiler. */
    private val directives: Boolean = false,
    /** `/…/` after anything that is no value. */
    private val patterns: Boolean = false,
) : Lexer {
    override fun line(
        text: CharSequence,
        state: LineState,
        out: Inks,
    ): LineState {
        var at = 0
        var after = state
        when (state.open) {
            Open.COMMENT -> {
                val (end, depth) = commentEnd(text, 0, state.depth)
                out.add(0, end, Ink.COMMENT)
                if (depth > 0) return state.copy(depth = depth)
                at = end
            }

            Open.STRING, Open.RAW -> {
                val end = text.stringEnd(0, state.close, escapes = state.open == Open.STRING)
                out.add(0, if (end < 0) text.length else end, Ink.STRING)
                if (end < 0) return state
                at = end
            }

            else -> {
                val first = text.blankEnd(0)
                if (directives && first < text.length && text[first] == '#') at = directive(text, first, out)
            }
        }
        after = LineState()
        while (at < text.length) {
            val char = text[at]
            val quotes = long.firstOrNull { text.has(at, it) }
            when {
                char == ' ' || char == '\t' -> {
                    at++
                }

                text.has(at, "//") -> {
                    out.add(at, text.length, Ink.COMMENT)
                    return after
                }

                text.has(at, "/*") -> {
                    val (end, depth) = commentEnd(text, at + 2, 1)
                    out.add(at, end, Ink.COMMENT)
                    if (depth > 0) return LineState(Open.COMMENT, depth = depth)
                    at = end
                }

                fenced && fence(text, at) != null -> {
                    val (begin, close) = fence(text, at)!!
                    val end = text.stringEnd(begin, close, escapes = false)
                    out.add(at, if (end < 0) text.length else end, Ink.STRING)
                    if (end < 0) return LineState(Open.RAW, close)
                    at = end
                }

                quotes != null -> {
                    val isRaw = quotes in raw
                    val end = text.stringEnd(at + quotes.length, quotes, escapes = !isRaw)
                    out.add(at, if (end < 0) text.length else end, Ink.STRING)
                    if (end < 0) return LineState(if (isRaw) Open.RAW else Open.STRING, quotes)
                    at = end
                }

                char == '"' || (char == '\'' && twoQuotes) -> {
                    val end = text.stringEnd(at + 1, char.toString())
                    val to = if (end < 0) text.length else end
                    out.add(at, to, Ink.STRING)
                    at = to
                }

                char == '\'' -> {
                    at = letter(text, at, out)
                }

                patterns && char == '/' && mayBePattern(text, at) -> {
                    val end = patternEnd(text, at)
                    out.add(at, end, Ink.STRING)
                    at = end
                }

                char.isDigit() -> {
                    val end = text.numberEnd(at)
                    out.add(at, end, Ink.NUMBER)
                    at = end
                }

                char == '@' && at + 1 < text.length && text[at + 1].startsWord() -> {
                    val end = text.wordEnd(at + 1)
                    out.add(at, end, Ink.KEYWORD)
                    at = end
                }

                char.startsWord() -> {
                    val end = text.wordEnd(at)
                    out.add(at, end, word(text, at, end))
                    at = end
                }

                else -> {
                    out.add(at, at + 1, Ink.PUNCTUATION)
                    at++
                }
            }
        }
        return after
    }

    private fun word(
        text: CharSequence,
        from: Int,
        end: Int,
    ): Ink {
        val word = text.subSequence(from, end).toString()
        val member = from > 0 && text[from - 1] == '.'
        val next = text.blankEnd(end)
        return when {
            word in keywords && !member -> Ink.KEYWORD

            word in types -> Ink.TYPE

            next < text.length && text[next] == '(' -> Ink.FUNCTION

            lifetimes && from > 2 && text.has(from - 3, "fn ") -> Ink.FUNCTION

            // Rust's macros.
            lifetimes && text.has(end, "!") && !text.has(end, "!=") -> Ink.FUNCTION

            word.first().isUpperCase() -> Ink.TYPE

            member -> Ink.PROPERTY

            else -> Ink.TEXT
        }
    }

    private fun commentEnd(
        text: CharSequence,
        from: Int,
        before: Int,
    ): Pair<Int, Int> {
        var at = from
        var depth = before
        while (at < text.length) {
            if (text.has(at, "*/")) {
                at += 2
                if (--depth == 0) return at to 0
            } else if (nests && text.has(at, "/*")) {
                at += 2
                depth++
            } else {
                at++
            }
        }
        return at to depth
    }

    private fun fence(
        text: CharSequence,
        from: Int,
    ): Pair<Int, String>? {
        if (from > 0 && text[from - 1].isWord()) return null
        var at = from
        while (at < text.length && at - from < 2 && text[at] in "br") at++
        val isRaw = text.subSequence(from, at).contains('r')
        val marks = at
        while (at < text.length && text[at] == '#') at++
        if (at >= text.length || text[at] != '"' || (!isRaw && (at == marks || marks > from))) return null
        val quotes = if (text.has(at, "\"\"\"")) "\"\"\"" else "\""
        return at + quotes.length to quotes + "#".repeat(at - marks)
    }

    private fun letter(
        text: CharSequence,
        from: Int,
        out: Inks,
    ): Int {
        val isLifetime =
            lifetimes && from + 1 < text.length && text[from + 1].startsWord() &&
                (from + 2 >= text.length || text[from + 2] != '\'')
        if (isLifetime) {
            val end = text.wordEnd(from + 1)
            out.add(from, end, Ink.TYPE)
            return end
        }
        val end = text.stringEnd(from + 1, "'")
        val to = if (end < 0) from + 1 else end
        out.add(from, to, if (end < 0) Ink.PUNCTUATION else Ink.STRING)
        return to
    }

    private fun directive(
        text: CharSequence,
        from: Int,
        out: Inks,
    ): Int {
        val begin = text.blankEnd(from + 1)
        val end = text.wordEnd(begin)
        out.add(from, end, Ink.KEYWORD)
        val word = text.subSequence(begin, end).toString()
        val file = text.blankEnd(end)
        if (word !in setOf("include", "import") || !text.has(file, "<")) return end
        val close = text.indexOf('>', file)
        val to = if (close < 0) text.length else close + 1
        out.add(file, to, Ink.STRING)
        return to
    }

    /** A division has a value before it, a pattern does not. */
    private fun mayBePattern(
        text: CharSequence,
        at: Int,
    ): Boolean {
        var before = at - 1
        while (before >= 0 && text[before].isWhitespace()) before--
        if (before >= 0 && text[before] in ")]}\"'`") return false
        if (before >= 0 && text[before].isWord()) {
            var from = before
            while (from > 0 && text[from - 1].isWord()) from--
            if (text.subSequence(from, before + 1).toString() !in BEFORE_PATTERN) return false
        }
        return patternEnd(text, at) > at + 1
    }

    private fun patternEnd(
        text: CharSequence,
        from: Int,
    ): Int {
        var at = from + 1
        var inClass = false
        while (at < text.length) {
            when (text[at]) {
                '\\' -> at++
                '[' -> inClass = true
                ']' -> inClass = false
                '/' -> if (!inClass) return text.wordEnd(at + 1)
            }
            at++
        }
        return from + 1
    }
}

private val BEFORE_PATTERN =
    setOf("return", "typeof", "case", "in", "of", "delete", "void", "throw", "new", "else", "do")

private fun words(text: String) = text.trim().split(Regex("\\s+")).toSet()

internal val swiftLexer =
    CodeLexer(
        words(
            """
            actor any as associatedtype async await break case catch class consuming continue convenience default defer
            deinit didSet do dynamic else enum extension fallthrough false fileprivate final for func get guard if import
            in indirect infix init inout internal is isolated lazy let macro mutating nil nonisolated nonmutating open
            operator optional override package postfix precedencegroup prefix private protocol public repeat required
            rethrows return self Self set some static struct subscript super switch throw throws true try typealias
            unowned var weak where while willSet
            """,
        ),
        nests = true,
        long = listOf("\"\"\""),
        fenced = true,
    )

internal val rustLexer =
    CodeLexer(
        words(
            """
            as async await box break const continue crate dyn else enum extern false fn for if impl in let loop match mod
            move mut pub ref return self Self static struct super trait true try type union unsafe use where while yield
            """,
        ),
        words("bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize"),
        nests = true,
        long = listOf("\""),
        lifetimes = true,
        fenced = true,
    )

private const val C_WORDS =
    """
    auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static
    struct switch typedef union volatile while true false NULL nullptr _Atomic _Bool _Generic _Static_assert
    """

private const val C_TYPES =
    """
    bool char double float int long short signed unsigned void size_t ssize_t int8_t int16_t int32_t int64_t uint8_t
    uint16_t uint32_t uint64_t intptr_t uintptr_t ptrdiff_t FILE
    """

internal val cLexer = CodeLexer(words(C_WORDS), words(C_TYPES), directives = true)

internal val cppLexer =
    CodeLexer(
        words(C_WORDS) +
            words(
                """
                alignas alignof and asm catch class co_await co_return co_yield concept consteval constexpr constinit
                const_cast decltype delete dynamic_cast explicit export final friend import module mutable namespace new
                noexcept not operator or override private protected public reinterpret_cast requires static_assert
                static_cast template this thread_local throw try typeid typename using virtual
                """,
            ),
        words(C_TYPES) + words("char8_t char16_t char32_t wchar_t string vector map set"),
        directives = true,
    )

internal val javaLexer =
    CodeLexer(
        words(
            """
            abstract actual annotation as assert async await base break by case catch class companion const constructor
            continue crossinline data default delegate do dynamic else enum event expect extends extension external false
            final finally for foreach fun get goto if implements import in infix init inline inner instanceof interface
            internal is late lateinit lock mixin module namespace native new noinline null object open operator out
            override package params permits private protected public readonly record reified required return sealed set
            static strictfp struct super suspend switch synchronized tailrec this throw throws transient true try
            typealias typeof using val value var vararg virtual volatile when where while with yield
            """,
        ),
        words("bool boolean byte char decimal double float int long sbyte short string uint ulong ushort void"),
        long = listOf("\"\"\""),
    )

internal val goLexer =
    CodeLexer(
        words(
            """
            break case chan const continue default defer else fallthrough false for func go goto if import interface iota
            map nil package range return select struct switch true type var
            """,
        ),
        words(
            """
            any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string
            uint uint8 uint16 uint32 uint64 uintptr
            """,
        ),
        long = listOf("`"),
        raw = listOf("`"),
    )

private const val JS_WORDS =
    """
    as async await break case catch class const continue debugger default delete do else export extends false finally for
    from function get if import in instanceof let new null of return set static super switch this throw true try typeof
    undefined var void while with yield
    """

internal val javascriptLexer =
    CodeLexer(words(JS_WORDS), long = listOf("`"), twoQuotes = true, patterns = true)

internal val typescriptLexer =
    CodeLexer(
        words(JS_WORDS) +
            words(
                """
                abstract asserts declare enum implements infer interface is keyof namespace override private protected
                public readonly satisfies type unique
                """,
            ),
        words("any bigint boolean never number object string symbol unknown"),
        long = listOf("`"),
        twoQuotes = true,
        patterns = true,
    )
