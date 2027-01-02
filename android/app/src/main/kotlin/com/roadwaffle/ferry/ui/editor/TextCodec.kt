package com.roadwaffle.ferry.ui.editor

import kotlinx.serialization.Serializable
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.Charset
import java.nio.charset.CodingErrorAction

/** How a text was written, so that it is written back the same way (SPEC §22.2). */
@Serializable
internal data class TextFormat(
    val encoding: Encoding = Encoding.UTF_8,
    /** The bytes at its start that say its encoding. */
    val mark: Boolean = false,
    val ending: Ending = Ending.LF,
)

internal enum class Encoding(
    val charset: Charset,
    private vararg val mark: Int,
) {
    UTF_8(Charsets.UTF_8, 0xEF, 0xBB, 0xBF),
    UTF_16LE(Charsets.UTF_16LE, 0xFF, 0xFE),
    UTF_16BE(Charsets.UTF_16BE, 0xFE, 0xFF),
    LATIN_1(Charsets.ISO_8859_1),
    ;

    val markBytes: ByteArray get() = ByteArray(mark.size) { mark[it].toByte() }

    companion object {
        /** The encoding a mark at the start names. */
        fun marked(bytes: ByteArray): Encoding? =
            entries.firstOrNull { one ->
                one.mark.isNotEmpty() && bytes.size >= one.mark.size &&
                    one.mark.indices.all { bytes[it] == one.mark[it].toByte() }
            }
    }
}

internal enum class Ending(
    val text: String,
) {
    LF("\n"),
    CRLF("\r\n"),
    CR("\r"),
}

internal class DecodedText(
    /** Every line ends with a line feed here, whatever it ends with in the file. */
    val text: String,
    val format: TextFormat,
)

internal object TextCodec {
    /** The text in a file, or `null` when it is no text. */
    fun decode(bytes: ByteArray): DecodedText? {
        val marked = Encoding.marked(bytes)
        if (!isText(bytes, marked)) return null
        marked?.let { encoding ->
            val start = encoding.markBytes.size
            read(bytes, start, bytes.size, encoding.charset)?.let { return decoded(it, encoding, mark = true) }
        }
        val plain = read(bytes, 0, bytes.size, Charsets.UTF_8).takeIf { marked == null }
        return if (plain != null) {
            decoded(plain, Encoding.UTF_8, mark = false)
        } else {
            decoded(String(bytes, Charsets.ISO_8859_1), Encoding.LATIN_1, mark = false)
        }
    }

    /** No text has a zero byte near its start, unless it says it is UTF-16. */
    private fun isText(
        bytes: ByteArray,
        marked: Encoding?,
    ) = marked == Encoding.UTF_16LE || marked == Encoding.UTF_16BE ||
        (0 until minOf(bytes.size, LOOKED_AT)).none { bytes[it] == 0.toByte() }

    private fun decoded(
        text: String,
        encoding: Encoding,
        mark: Boolean,
    ) = DecodedText(text.withLineFeeds(), TextFormat(encoding, mark, endingOf(text)))

    /**
     * Mixed endings become the one most lines have: a stray one from elsewhere does not change every other line
     * of a file.
     */
    private fun endingOf(text: String): Ending {
        var both = 0
        var returns = 0
        var feeds = 0
        for (at in text.indices) {
            when (text[at]) {
                '\r' -> if (at + 1 < text.length && text[at + 1] == '\n') both++ else returns++
                '\n' -> if (at == 0 || text[at - 1] != '\r') feeds++
            }
        }
        return when {
            both == 0 && returns == 0 -> Ending.LF
            both >= feeds && both >= returns -> Ending.CRLF
            feeds >= returns -> Ending.LF
            else -> Ending.CR
        }
    }

    /** The format it was really written in: text that no longer fits Latin-1 is written as UTF-8. */
    fun formatFor(
        text: String,
        format: TextFormat,
    ): TextFormat =
        if (format.encoding == Encoding.LATIN_1 && text.any { it.code > LATIN_1_LAST }) {
            format.copy(encoding = Encoding.UTF_8, mark = false)
        } else {
            format
        }

    fun encode(
        text: String,
        format: TextFormat,
    ): ByteArray {
        val fitting = formatFor(text, format)
        val ended = if (fitting.ending == Ending.LF) text else text.replace("\n", fitting.ending.text)
        val body = ended.toByteArray(fitting.encoding.charset)
        return if (fitting.mark) fitting.encoding.markBytes + body else body
    }

    internal fun read(
        bytes: ByteArray,
        from: Int,
        to: Int,
        charset: Charset,
    ): String? =
        try {
            charset
                .newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT)
                .decode(ByteBuffer.wrap(bytes, from, to - from))
                .toString()
        } catch (_: CharacterCodingException) {
            null
        }

    private const val LOOKED_AT = 8192
    private const val LATIN_1_LAST = 0xFF
}

/** The only line ending there is inside Ferry. */
internal fun String.withLineFeeds(): String =
    if (indexOf('\r') < 0) this else replace("\r\n", "\n").replace('\r', '\n')
