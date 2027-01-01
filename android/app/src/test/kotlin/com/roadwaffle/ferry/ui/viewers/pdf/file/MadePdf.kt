package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.Deflater

/** A small PDF, written here byte by byte, in each of the ways that one can be. */
internal class MadePdf {
    val objects = sortedMapOf<Int, ByteArray>()
    var trailer = "/Root 1 0 R"

    fun put(
        number: Int,
        text: String,
    ) = apply { objects[number] = text.toByteArray(Charsets.ISO_8859_1) }

    fun stream(
        number: Int,
        facts: String,
        bytes: ByteArray,
    ) = apply {
        objects[number] = "<<$facts/Length ${bytes.size}>>\nstream\n".bytes() + bytes + "\nendstream".bytes()
    }

    fun stream(
        number: Int,
        facts: String,
        text: String,
    ) = stream(number, facts, text.bytes())

    private fun isStream(bytes: ByteArray) = "endstream" in String(bytes, Charsets.ISO_8859_1)

    private class Out : ByteArrayOutputStream() {
        val places = sortedMapOf<Int, Int>()

        fun put(text: String) = write(text.bytes())

        fun add(
            number: Int,
            bytes: ByteArray,
        ) {
            places[number] = size()
            put("$number 0 obj\n")
            write(bytes)
            put("\nendobj\n")
        }

        fun rows(all: Map<Int, Int>) {
            for ((number, place) in all) put("$number 1\n${place.toString().padStart(10, '0')} 00000 n \n")
        }
    }

    /** With a table of places, as the oldest documents have it. */
    fun table(): ByteArray {
        val out = Out()
        out.put("%PDF-1.4\n")
        for ((number, bytes) in objects) out.add(number, bytes)
        val start = out.size()
        out.put("xref\n0 1\n0000000000 65535 f \n")
        out.rows(out.places)
        out.put("trailer\n<</Size ${objects.lastKey() + 1}$trailer>>\nstartxref\n$start\n%%EOF\n")
        return out.toByteArray()
    }

    /** What is not a stream is packed in one, and so are the places. */
    fun packed(): ByteArray {
        val out = Out()
        out.put("%PDF-1.5\n")
        val (streams, plain) = objects.entries.partition { isStream(it.value) }
        for ((number, bytes) in streams) out.add(number, bytes)
        val pack = objects.lastKey() + 1
        out.add(pack, pack(plain.map { it.key to it.value }))
        val list = pack + 1
        out.places[list] = out.size()
        val rows = ByteArrayOutputStream()
        // Each row is less the one before it, as the predictor wants it.
        var before = ByteArray(5)
        for (number in 0..list) {
            val at = plain.indexOfFirst { it.key == number }
            val row =
                when {
                    at >= 0 -> {
                        byteArrayOf(2, (pack shr 16).toByte(), (pack shr 8).toByte(), pack.toByte(), at.toByte())
                    }

                    number in out.places -> {
                        out.places.getValue(number).let {
                            byteArrayOf(
                                1,
                                (it shr 16).toByte(),
                                (
                                    it shr
                                        8
                                ).toByte(),
                                it.toByte(),
                                0,
                            )
                        }
                    }

                    else -> {
                        ByteArray(5)
                    }
                }
            rows.write(2)
            rows.write(ByteArray(5) { (row[it] - before[it]).toByte() })
            before = row
        }
        val bytes = deflate(rows.toByteArray())
        val facts = "/Type/XRef/W[1 3 1]/Size ${list + 1}/Filter/FlateDecode/DecodeParms<</Predictor 12/Columns 5>>"
        val start = out.size()
        out.put("$list 0 obj<<$facts$trailer/Length ${bytes.size}>>stream\r\n")
        out.write(bytes)
        out.put("\nendstream endobj\nstartxref\n$start\n%%EOF")
        return out.toByteArray()
    }

    private fun pack(all: List<Pair<Int, ByteArray>>): ByteArray {
        val inside = ByteArrayOutputStream()
        val head = StringBuilder()
        for ((number, bytes) in all) {
            head.append("$number ${inside.size()} ")
            inside.write(bytes)
            inside.write(10)
        }
        val packed = deflate(head.toString().bytes() + inside.toByteArray())
        val facts = "/Type/ObjStm/N ${all.size}/First ${head.length}/Filter/FlateDecode/Length ${packed.size}"
        return "<<$facts>>stream\n".bytes() + packed + "\nendstream".bytes()
    }

    /** With a table in which the packed objects are free, and a stream beside it that has them. */
    fun both(): ByteArray {
        val out = Out()
        out.put("%PDF-1.5\n")
        val hidden = objects.entries.filter { !isStream(it.value) && it.key > 2 }.map { it.key to it.value }
        for ((number, bytes) in objects) if (hidden.none { it.first == number }) out.add(number, bytes)
        val pack = objects.lastKey() + 1
        val seen = out.places.toMap()
        out.add(pack, pack(hidden))
        val rows = ByteArrayOutputStream()
        hidden.forEachIndexed { at, _ -> rows.write(byteArrayOf(2, 0, 0, pack.toByte(), at.toByte())) }
        out.places
            .getValue(
                pack,
            ).let { rows.write(byteArrayOf(1, (it shr 16).toByte(), (it shr 8).toByte(), it.toByte(), 0)) }
        val index = (hidden.map { it.first } + pack).joinToString(" ") { "$it 1" }
        val beside = out.size()
        out.put("${pack + 1} 0 obj<</Type/XRef/W[1 3 1]/Size ${pack + 2}/Index[$index]/Length ${rows.size()}>>stream\n")
        out.write(rows.toByteArray())
        out.put("\nendstream endobj\n")
        val start = out.size()
        out.put("xref\n0 1\n0000000000 65535 f \n")
        out.rows(seen)
        for ((number) in hidden) out.put("$number 1\n0000000000 00000 f \n")
        out.put("trailer<</Size ${pack + 2}$trailer/XRefStm $beside>>\nstartxref\n$start\n%%EOF")
        return out.toByteArray()
    }

    companion object {
        /** Objects that take the place of older ones, written after the end. */
        fun update(
            before: ByteArray,
            changes: Map<Int, String>,
            size: Int,
        ): ByteArray {
            val text = String(before, Charsets.ISO_8859_1)
            val old =
                text
                    .substringAfterLast("startxref")
                    .trim()
                    .substringBefore('\n')
                    .trim()
                    .toInt()
            val out = Out()
            out.write(before)
            for ((number, one) in changes) out.add(number, one.bytes())
            val start = out.size()
            out.put("xref\n")
            out.rows(out.places)
            out.put("trailer<</Size $size/Root 1 0 R/Prev $old>>\nstartxref\n$start\n%%EOF\n")
            return out.toByteArray()
        }

        fun deflate(bytes: ByteArray): ByteArray {
            val deflater = Deflater()
            deflater.setInput(bytes)
            deflater.finish()
            val out = ByteArrayOutputStream()
            val part = ByteArray(4096)
            while (!deflater.finished()) out.write(part, 0, deflater.deflate(part))
            deflater.end()
            return out.toByteArray()
        }

        /** Pages from object 10 on, and what draws them from 30 on. Each is 200 by 400, with a picture at 20, 300. */
        fun pages(
            count: Int,
            content: (Int) -> String = { "q 50 0 0 40 20 300 cm /P Do Q" },
        ) = MadePdf().apply {
            put(1, "<</Type/Catalog/Pages 2 0 R>>")
            val kids = (0 until count).joinToString(" ") { "${10 + it} 0 R" }
            put(2, "<</Type/Pages/Count $count/Kids[$kids]/MediaBox[0 0 200 400]/Resources<</XObject<</P 3 0 R>>>>>>")
            stream(3, "/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8", "x")
            for (page in 0 until count) {
                put(10 + page, "<</Type/Page/Parent 2 0 R/Contents ${30 + page} 0 R>>")
                stream(30 + page, "", content(page))
            }
        }
    }
}

internal fun String.bytes() = toByteArray(Charsets.ISO_8859_1)

internal fun ByteArray.pdf(
    folder: File,
    password: String? = null,
): PdfFile? = PdfFile.open(File.createTempFile("made", ".pdf", folder).also { it.writeBytes(this) }, password)
