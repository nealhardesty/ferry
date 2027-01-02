package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.InputStream
import java.io.InterruptedIOException
import java.io.OutputStream
import java.math.BigDecimal
import java.math.RoundingMode

/** An object of the document that is being made, by its number there. */
internal class MadeRef(
    val number: Int,
)

/** A dictionary made by Ferry itself: what is in it was looked at, and is written as it is. */
internal class MadeFacts(
    val facts: Map<String, Any?>,
)

/** Writes a document, one object after the other (ISO 32000-1, 7.5). Nothing is held but the places. */
internal class PdfWriter(
    private val into: OutputStream,
    /** The number here of an object of the document that is read, or 0 for none. */
    private val numberOf: (PdfRef) -> Int,
    private val get: (Any?) -> Any?,
) {
    private var places = LongArray(1024) { -1 }
    private var written = 0L
    private var last = 0

    init {
        put("%PDF-1.7\n%")
        // Says to whoever carries the file that it is not text.
        bytes(byteArrayOf(-30, -29, -49, -45, 10))
    }

    /** A number for an object that is written later. */
    fun reserve(): Int {
        if (++last >= places.size) places = places.copyOf(places.size * 2).also { it.fill(-1, last) }
        return last
    }

    private fun bytes(
        all: ByteArray,
        count: Int = all.size,
    ) {
        if (Thread.interrupted()) throw InterruptedIOException()
        into.write(all, 0, count)
        written += count
    }

    private fun put(text: String) = bytes(text.toByteArray(Charsets.ISO_8859_1))

    private fun begin(number: Int) {
        places[number] = written
        put("$number 0 obj\n")
    }

    fun value(
        number: Int,
        value: Any?,
    ) {
        begin(number)
        put(buildString { add(value) } + "\nendobj\n")
    }

    /** [from] is read to its end; how long it is, is only known then. */
    fun stream(
        number: Int,
        facts: Map<String, Any?>,
        from: InputStream,
    ) {
        val length = reserve()
        begin(number)
        put(buildString { add(MadeFacts(facts + ("Length" to MadeRef(length)))) } + "\nstream\n")
        val start = written
        val part = ByteArray(32 * 1024)
        from.use {
            while (true) {
                val count = it.read(part)
                if (count <= 0) break
                bytes(part, count)
            }
        }
        val size = written - start
        put("\nendstream\nendobj\n")
        value(length, size)
    }

    fun finish(root: Int) {
        val start = written
        put("xref\n0 ${last + 1}\n0000000000 65535 f \n")
        for (number in 1..last) {
            val place = places[number]
            put(if (place < 0) "0000000000 65535 f \n" else place.toString().padStart(10, '0') + " 00000 n \n")
        }
        put("trailer\n<</Size ${last + 1}/Root $root 0 R>>\nstartxref\n$start\n%%EOF\n")
        into.flush()
    }

    private fun StringBuilder.add(value: Any?) {
        when (value) {
            null, is Boolean, is Long -> {
                append(value)
            }

            is Double -> {
                append(
                    if (value.isFinite()) {
                        BigDecimal(
                            value,
                        ).setScale(10, RoundingMode.HALF_EVEN).stripTrailingZeros().toPlainString()
                    } else {
                        "0"
                    },
                )
            }

            is PdfName -> {
                name(value.text)
            }

            is PdfText -> {
                text(value.bytes)
            }

            is MadeRef -> {
                append(value.number).append(" 0 R")
            }

            is PdfRef -> {
                val number = numberOf(value)
                if (number == 0) append("null") else append(number).append(" 0 R")
            }

            is List<*> -> {
                append('[')
                value.forEachIndexed { at, one ->
                    if (at > 0) append(' ')
                    add(one)
                }
                append(']')
            }

            is MadeFacts -> {
                facts(value.facts)
            }

            is Map<*, *> -> {
                if (get(value["S"]).asName() in ACTIONS) append("null") else facts(value)
            }

            else -> {
                append("null")
            }
        }
    }

    private fun StringBuilder.facts(facts: Map<*, *>) {
        append("<<")
        for ((key, value) in facts) {
            if (value == null) continue
            name(key as String)
            append(' ')
            add(value)
        }
        append(">>")
    }

    private fun StringBuilder.name(text: String) {
        append('/')
        for (letter in text) {
            if (letter in '!'..'~' && letter !in "#()<>[]{}/%") {
                append(letter)
            } else if (letter.code in 1..0xFF) {
                append('#').append(letter.code.toString(16).padStart(2, '0'))
            }
        }
    }

    private fun StringBuilder.text(bytes: ByteArray) {
        append('(')
        for (byte in bytes) {
            when (val letter = (byte.toInt() and 0xFF).toChar()) {
                '(', ')', '\\' -> append('\\').append(letter)
                '\r' -> append("\\r")
                '\n' -> append("\\n")
                else -> append(letter)
            }
        }
        append(')')
    }

    companion object {
        /** What a reader may be told to do (ISO 32000-2, table 201). Nothing else that is taken along has such an S. */
        private val ACTIONS =
            setOf(
                "GoTo",
                "GoToR",
                "GoToE",
                "GoToDp",
                "Launch",
                "Thread",
                "URI",
                "Sound",
                "Movie",
                "Hide",
                "Named",
                "SubmitForm",
                "ResetForm",
                "ImportData",
                "JavaScript",
                "SetOCGState",
                "Rendition",
                "Trans",
                "GoTo3DView",
                "RichMediaExecute",
            )
    }
}
