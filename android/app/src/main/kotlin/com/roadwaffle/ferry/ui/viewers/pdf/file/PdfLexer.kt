package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.ByteArrayOutputStream

/** Reads one value after the other (ISO 32000-1, 7.2 and 7.3). It passes over what does not belong there. */
internal class PdfLexer(
    private val from: PdfBytes,
    var at: Long = 0,
    /** Whether `12 0 R` is an object elsewhere: it is not among instructions that draw. */
    private val refs: Boolean = true,
    /** Opens the strings of a locked document. */
    private val unlock: ((ByteArray) -> ByteArray)? = null,
) {
    private var values = 0

    /** A value, a [PdfWord], or [PdfEnd]. */
    fun next(depth: Int = 0): Any? {
        // Of instructions there may be any number; of what is in one object, not.
        if (depth == 0) values = 0
        if (++values > MOST_VALUES) fault("too much in one object")
        skipSpace()
        return when (val byte = from.at(at)) {
            -1 -> {
                PdfEnd
            }

            '/'.code -> {
                at++
                PdfName(name())
            }

            '('.code -> {
                at++
                text(letters())
            }

            '<'.code -> {
                at++
                if (from.at(at) == '<'.code) {
                    at++
                    facts(depth)
                } else {
                    text(digits())
                }
            }

            '>'.code -> {
                at++
                if (from.at(at) != '>'.code) return PdfWord(">")
                at++
                CLOSED
            }

            '['.code -> {
                at++
                list(depth)
            }

            ']'.code, '{'.code, '}'.code, ')'.code -> {
                at++
                PdfWord(byte.toChar().toString())
            }

            else -> {
                if (byte in NUMBER) number() else word()
            }
        }
    }

    /**
     * Goes past the "EI" that ends a picture among instructions, looked for from [start] on and not further than
     * [near]. What follows it must be letters: the picture's own bytes may hold an "EI" too.
     */
    fun endsPicture(
        start: Long,
        near: Int,
    ): Boolean {
        val back = at
        at = start
        while (at - start <= near) {
            if (from.at(at) < 0) break
            val begins = at == start || isSpace(from.at(at - 1))
            if (begins && from.at(at) == 'E'.code && from.at(at + 1) == 'I'.code && !isRegular(from.at(at + 2))) {
                if ((2L..12L).all {
                        from.at(at + it).let { byte ->
                            byte < 0x7F &&
                                (byte >= 0x20 || byte < 0 || isSpace(byte))
                        }
                    }
                ) {
                    at += 2
                    return true
                }
            }
            at++
        }
        // Of what passed by nothing can be seen again; then the place is not used any more.
        at = back
        return false
    }

    private fun skipSpace() {
        while (true) {
            val byte = from.at(at)
            when {
                isSpace(byte) -> at++
                byte == '%'.code -> while (from.at(at) !in LINE_END) at++
                else -> return
            }
        }
    }

    private fun name(): String {
        val out = StringBuilder()
        while (true) {
            val byte = from.at(at)
            if (!isRegular(byte)) return out.toString()
            at++
            val (one, two) = if (byte == '#'.code) hex(from.at(at)) to hex(from.at(at + 1)) else -1 to -1
            if (one >= 0 && two >= 0) {
                at += 2
                out.append((one * 16 + two).toChar())
            } else {
                out.append(byte.toChar())
            }
            if (out.length > LONGEST_NAME) fault("a name without an end")
        }
    }

    private fun word(): Any? {
        val out = StringBuilder()
        while (true) {
            val byte = from.at(at)
            if (!isRegular(byte)) break
            at++
            out.append(byte.toChar())
            if (out.length > LONGEST_NAME) fault("a word without an end")
        }
        return when (val text = out.toString()) {
            "true" -> true
            "false" -> false
            "null" -> null
            else -> PdfWord(text)
        }
    }

    private fun number(): Any {
        val start = at
        var whole = 0L
        var real = 0.0
        var part = 0.0
        var minus = false
        var digits = 0
        var over = false
        while (true) {
            val byte = from.at(at)
            when {
                over && byte in NUMBER -> {
                    Unit
                }

                byte == '-'.code && digits == 0 -> {
                    minus = true
                }

                byte == '+'.code && digits == 0 -> {
                    Unit
                }

                byte == '.'.code && part == 0.0 -> {
                    part = 1.0
                }

                byte in DIGITS -> {
                    val digit = byte - '0'.code
                    digits++
                    if (part > 0) {
                        part /= 10
                        real += digit * part
                    } else {
                        real = real * 10 + digit
                        whole = if (digits <= 18) whole * 10 + digit else Long.MAX_VALUE
                    }
                }

                // "1.2.3" and "5-3" stand in real files: the rest is not counted.
                byte in NUMBER -> {
                    over = true
                }

                else -> {
                    break
                }
            }
            at++
            if (at - start > LONGEST_NUMBER) fault("a number without an end")
        }
        if (part > 0) return if (minus) -real else real
        if (refs && !minus && digits > 0 && whole <= Int.MAX_VALUE && isRef()) return PdfRef(whole.toInt())
        return if (minus) -whole else whole
    }

    /** Whether "0 R" follows, which is then passed. */
    private fun isRef(): Boolean {
        var place = at

        fun space(): Boolean {
            val start = place
            while (isSpace(from.at(place)) && place - start < LONGEST_NUMBER) place++
            return place > start
        }
        if (!space() || from.at(place) !in DIGITS) return false
        val start = place
        while (from.at(place) in DIGITS && place - start < 6) place++
        if (!space() || from.at(place) != 'R'.code || isRegular(from.at(place + 1))) return false
        at = place + 1
        return true
    }

    private fun text(bytes: ByteArray) = PdfText(unlock?.invoke(bytes) ?: bytes)

    private fun letters(): ByteArray {
        val out = ByteArrayOutputStream()
        var inside = 1
        while (true) {
            val byte = from.at(at++)
            when (byte) {
                -1 -> fault("a string without an end")
                '('.code -> inside++
                ')'.code -> if (--inside == 0) return out.toByteArray()
            }
            when (byte) {
                '\\'.code -> {
                    escaped()?.let(out::write)
                }

                '\r'.code -> {
                    if (from.at(at) == '\n'.code) at++
                    out.write('\n'.code)
                }

                else -> {
                    out.write(byte)
                }
            }
            if (out.size() > LONGEST_TEXT) fault("a string too long")
        }
    }

    private fun escaped(): Int? {
        val byte = from.at(at++)
        return when (byte) {
            'n'.code -> {
                '\n'.code
            }

            'r'.code -> {
                '\r'.code
            }

            't'.code -> {
                '\t'.code
            }

            'b'.code -> {
                '\b'.code
            }

            'f'.code -> {
                0x0C
            }

            '\n'.code -> {
                null
            }

            '\r'.code -> {
                null.also { if (from.at(at) == '\n'.code) at++ }
            }

            in OCTAL -> {
                var code = byte - '0'.code
                repeat(2) { if (from.at(at) in OCTAL) code = code * 8 + from.at(at++) - '0'.code }
                code and 0xFF
            }

            -1 -> {
                fault("a string without an end")
            }

            else -> {
                byte
            }
        }
    }

    private fun digits(): ByteArray {
        val out = ByteArrayOutputStream()
        var half = -1
        while (true) {
            val byte = from.at(at++)
            if (byte == -1) fault("a string without an end")
            if (byte == '>'.code) break
            val digit = hex(byte)
            if (digit < 0) continue
            if (half < 0) {
                half = digit
            } else {
                out.write(half * 16 + digit)
                half = -1
            }
            if (out.size() > LONGEST_TEXT) fault("a string too long")
        }
        if (half >= 0) out.write(half * 16)
        return out.toByteArray()
    }

    private fun list(depth: Int): List<Any?> {
        if (depth >= DEEPEST) fault("too deep")
        val out = ArrayList<Any?>()
        while (true) {
            val before = at
            val value = next(depth + 1)
            when {
                value is PdfWord && value.text == "]" -> {
                    break
                }

                value is PdfEnd || value == CLOSED || value in BREAKS -> {
                    at = before
                    break
                }

                value is PdfWord -> {
                    Unit
                }

                else -> {
                    out += value
                }
            }
        }
        out.trimToSize()
        return out
    }

    private fun facts(depth: Int): Map<String, Any?> {
        if (depth >= DEEPEST) fault("too deep")
        val out = LinkedHashMap<String, Any?>()
        while (true) {
            val before = at
            val key = next(depth + 1)
            if (key == CLOSED) break
            if (key is PdfEnd || key in BREAKS) {
                at = before
                break
            }
            if (key !is PdfName) continue
            val there = at
            val value = next(depth + 1)
            if (value is PdfEnd || value is PdfWord) {
                // A key without a value: what follows it is read again.
                at = there
                if (value is PdfWord && value != CLOSED && value !in BREAKS) next(depth + 1)
                continue
            }
            out[key.text] = value
        }
        return out
    }

    companion object {
        private val CLOSED = PdfWord(">>")

        /** What can only stand after an object: its end was forgotten. */
        private val BREAKS =
            listOf(
                "endobj",
                "obj",
                "stream",
                "endstream",
                "xref",
                "trailer",
                "startxref",
            ).map(::PdfWord)
        private const val DEEPEST = 100
        private const val MOST_VALUES = 1_000_000
        private const val LONGEST_NAME = 4_096
        private const val LONGEST_NUMBER = 400
        private const val LONGEST_TEXT = 8 * 1024 * 1024
        private val DIGITS = '0'.code..'9'.code
        private val OCTAL = '0'.code..'7'.code
        private val NUMBER = "+-.0123456789".map(Char::code).toSet().let { all -> BooleanArray(256) { it in all } }
        private val DELIMITERS = "()<>[]{}/%".map(Char::code).toSet().let { all -> BooleanArray(256) { it in all } }
        private val LINE_END = setOf(-1, '\n'.code, '\r'.code)

        private operator fun BooleanArray.contains(byte: Int) = byte in 0..0xFF && this[byte]

        fun isSpace(byte: Int) =
            byte == 0x20 || byte == 0x0A || byte == 0x0D || byte == 0x09 || byte == 0x0C || byte == 0

        private fun isDelimiter(byte: Int) = byte in DELIMITERS

        fun isRegular(byte: Int) = byte >= 0 && !isSpace(byte) && !isDelimiter(byte)

        fun hex(byte: Int) =
            when (byte) {
                in DIGITS -> byte - '0'.code
                in 'a'.code..'f'.code -> byte - 'a'.code + 10
                in 'A'.code..'F'.code -> byte - 'A'.code + 10
                else -> -1
            }
    }
}
