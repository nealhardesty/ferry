package com.roadwaffle.ferry.ui.viewers.pdf.file

/**
 * What a PDF is made of (ISO 32000-1, 7.3). Whole numbers are `Long`, others `Double`; an array is a `List` and a
 * dictionary a `Map` by its keys' text; `true`, `false` and `null` are themselves.
 */
internal data class PdfName(
    val text: String,
)

internal class PdfText(
    val bytes: ByteArray,
)

/** An object that stands elsewhere, by its number. */
internal data class PdfRef(
    val number: Int,
)

/** Bytes that stand in the file from [start] on, with the facts about them. */
internal class PdfStream(
    val facts: Map<*, *>,
    val start: Long,
    val length: Long,
    val number: Int,
    val generation: Int,
)

/** Anything else that is written there: `obj`, `endstream`, or an instruction that draws. */
internal data class PdfWord(
    val text: String,
)

internal object PdfEnd

/** The file is not as it should be at this place. */
internal class PdfFault(
    why: String,
) : Exception(why)

internal fun fault(why: String): Nothing = throw PdfFault(why)

internal fun Any?.asName() = (this as? PdfName)?.text

internal fun Any?.asLong() = (this as? Number)?.toLong()

internal fun Any?.asInt() = asLong()?.coerceIn(Int.MIN_VALUE.toLong(), Int.MAX_VALUE.toLong())?.toInt()

/** A dictionary, or the facts of a stream. */
internal fun Any?.asFacts(): Map<*, *>? = this as? Map<*, *> ?: (this as? PdfStream)?.facts

/** The text of a name or a string, a character for each byte: for comparing, not for showing. */
internal fun Any?.asKey() = asName() ?: (this as? PdfText)?.bytes?.toString(Charsets.ISO_8859_1)

/** A string that is meant to be read by people (7.9.2.2), on one line. */
internal fun PdfText.words(): String {
    val from = bytes

    fun begins(vararg mark: Int) = from.size >= mark.size && mark.indices.all { from[it].toInt() and 0xFF == mark[it] }
    val text =
        when {
            begins(0xFE, 0xFF) -> String(from, 2, from.size - 2, Charsets.UTF_16BE).replace(LANGUAGE, "")
            begins(0xFF, 0xFE) -> String(from, 2, from.size - 2, Charsets.UTF_16LE).replace(LANGUAGE, "")
            begins(0xEF, 0xBB, 0xBF) -> String(from, 3, from.size - 3, Charsets.UTF_8)
            else -> from.map { pdfLetter(it.toInt() and 0xFF) }.joinToString("")
        }
    return text
        .map {
            if (it.isISOControl() ||
                it.isWhitespace()
            ) {
                ' '
            } else {
                it
            }
        }.joinToString("")
        .replace(SPACES, " ")
        .trim()
}

/** Between two of these signs stands the language of what follows. */
private val LANGUAGE = Regex("\u001B[^\u001B]{0,16}\u001B")
private val SPACES = Regex(" {2,}")

/** PDFDocEncoding (annex D.3): Latin-1, but for these. */
internal fun pdfLetter(code: Int): Char =
    when (code) {
        in 0x18..0x1F -> ACCENTS[code - 0x18]
        in 0x80..0xA0 -> SIGNS[code - 0x80]
        else -> code.toChar()
    }

private const val ACCENTS = "\u02D8\u02C7\u02C6\u02D9\u02DD\u02DB\u02DA\u02DC"
private const val SIGNS =
    "\u2022\u2020\u2021\u2026\u2014\u2013\u0192\u2044\u2039\u203A\u2212\u2030\u201E\u201C\u201D\u2018" +
        "\u2019\u201A\u2122\uFB01\uFB02\u0141\u0152\u0160\u0178\u017D\u0131\u0142\u0153\u0161\u017E\uFFFD\u20AC"

/** Turns text into PDFDocEncoding, for an older password. Null where a letter is not in it. */
internal fun pdfBytes(text: String): ByteArray? {
    val codes = text.map { letter -> (0..0xFF).firstOrNull { pdfLetter(it) == letter } ?: return null }
    return ByteArray(codes.size) { codes[it].toByte() }
}
