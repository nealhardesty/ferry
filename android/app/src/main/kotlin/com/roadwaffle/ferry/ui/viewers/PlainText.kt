package com.roadwaffle.ferry.ui.viewers

import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.Charset
import java.nio.charset.CodingErrorAction

private val utf8Mark = listOf(0xEF, 0xBB, 0xBF).map { it.toByte() }
private val littleMark = listOf(0xFF, 0xFE).map { it.toByte() }
private val bigMark = listOf(0xFE, 0xFF).map { it.toByte() }

/** The text of a file, with a line feed at the end of each line, or `null` when it is not a text. */
fun plainText(bytes: ByteArray): String? {
    fun starts(mark: List<Byte>) = bytes.size >= mark.size && mark.indices.all { bytes[it] == mark[it] }

    fun read(
        charset: Charset,
        mark: List<Byte> = emptyList(),
    ) = decode(bytes.copyOfRange(mark.size, bytes.size), charset)
    val whole =
        when {
            starts(utf8Mark) -> read(Charsets.UTF_8, utf8Mark)

            starts(littleMark) -> read(Charsets.UTF_16LE, littleMark)

            starts(bigMark) -> read(Charsets.UTF_16BE, bigMark)

            // No text has a zero byte in it, unless it says it is UTF-16.
            bytes.contains(0) -> null

            else -> read(Charsets.UTF_8) ?: read(Charsets.ISO_8859_1)
        }
    return whole?.replace("\r\n", "\n")
}

private fun decode(
    bytes: ByteArray,
    charset: Charset,
): String? =
    try {
        charset
            .newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (_: CharacterCodingException) {
        null
    }
