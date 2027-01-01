package com.roadwaffle.ferry.ui.viewers.pdf.file

import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream

class PdfPicturesTest {
    @get:Rule val folder = TemporaryFolder()

    private fun pictures(
        made: MadePdf,
        page: Int = 0,
    ) = made.table().pdf(folder.root)!!.use { it.pictures(page) }

    private fun drawn(content: String) = pictures(MadePdf.pages(1) { content })

    private fun facts(more: String) =
        pictures(MadePdf.pages(1).put(10, "<</Type/Page/Parent 2 0 R/Contents 30 0 R$more>>"))

    @Test
    fun `a picture stands where the renderer draws it, however the page is turned and cut`() {
        // 50 by 40, 20 from the left and 300 from the foot of a page of 200 by 400.
        assertEquals(listOf(Rect(20f, 60f, 70f, 100f)), facts(""))
        assertEquals(listOf(Rect(300f, 20f, 340f, 70f)), facts("/Rotate 90"))
        assertEquals(listOf(Rect(130f, 300f, 180f, 340f)), facts("/Rotate 180"))
        assertEquals(listOf(Rect(60f, 130f, 100f, 180f)), facts("/Rotate 270"))
        assertEquals(listOf(Rect(60f, 130f, 100f, 180f)), facts("/Rotate -90"))
        assertEquals(listOf(Rect(10f, 40f, 60f, 80f)), facts("/CropBox[10 20 190 380]"))
        assertEquals(listOf(Rect(280f, 10f, 320f, 60f)), facts("/CropBox[10 20 190 380]/Rotate 90"))
        // Its corners in another order, and larger than the page.
        assertEquals(listOf(Rect(10f, 40f, 60f, 80f)), facts("/CropBox[500 380 10 20]"))
        // Only what is seen of it.
        assertEquals(listOf(Rect(0f, 40f, 40f, 80f)), facts("/CropBox[30 20 190 380]"))
        assertEquals(emptyList<Rect>(), facts("/CropBox[100 20 190 380]"))
    }

    @Test
    fun `measures are kept and given back, and a path can cut a picture`() {
        assertEquals(
            listOf(Rect(0f, 390f, 10f, 400f), Rect(100f, 200f, 120f, 210f)),
            drawn("q q 2 0 0 2 0 0 cm 5 0 0 5 0 0 cm /P Do Q Q Q 1 0 0 1 100 190 cm 20 0 0 10 0 0 cm /P Do"),
        )
        assertEquals(
            listOf(Rect(50f, 300f, 60f, 350f), Rect(0f, 200f, 100f, 400f)),
            drawn("q 50 50 10 50 re W n 100 0 0 200 0 0 cm /P Do Q 100 0 0 200 0 0 cm /P Do"),
        )
        // Turned by 45 degrees: the box round it.
        assertEquals(listOf(Rect(90f, 280f, 110f, 300f)), drawn("10 10 -10 10 100 100 cm /P Do"))
    }

    @Test
    fun `pictures among the instructions, masks, and what only looks like an end`() {
        val picture = "BI /W 4 /H 2 /BPC 8 /CS /G ID EI EI \u00FF\u00FE EI Q"
        assertEquals(listOf(Rect(0f, 380f, 20f, 400f)), drawn("q 20 0 0 20 0 0 cm $picture"))
        assertEquals(1, drawn("q 20 0 0 20 0 0 cm BI /W 8 /H 8 /F /AHx ID 00 EI Q 0 0 m")?.size)
        assertEquals(0, drawn("q 20 0 0 20 0 0 cm BI /W 8 /H 1 /IM true ID x EI Q")?.size)
        assertNull(drawn("BI /W 8 /H 8 /F /DCT ID never ends"))
        val mask = MadePdf.pages(1).stream(3, "/Subtype/Image/ImageMask true/Width 8/Height 1", "x")
        assertEquals(0, pictures(mask)?.size)
    }

    @Test
    fun `forms have a measure, an edge and things of their own`() {
        val made =
            MadePdf.pages(1) { "q 2 0 0 2 10 10 cm /F Do Q /F Do" }.apply {
                put(2, "<</Kids[10 0 R]/MediaBox[0 0 200 400]/Resources<</XObject<</F 40 0 R/P 3 0 R>>>>>>")
                val facts = "/Subtype/Form/Matrix[1 0 0 1 5 5]/BBox[0 0 10 50]/Resources<</XObject<</G 41 0 R>>>>"
                stream(40, facts, "q 20 0 0 20 0 0 cm /G Do")
                // Without things of its own it uses those around it, and it draws itself without end.
                stream(41, "/Subtype/Form/Resources<</XObject<</X 3 0 R/F 40 0 R/G 41 0 R>>>>", "/X Do /F Do /G Do")
            }
        assertEquals(listOf(Rect(20f, 340f, 40f, 380f), Rect(5f, 375f, 15f, 395f)), pictures(made))
    }

    @Test
    fun `contents in parts, packed in every way`() {
        val content = "q 50 0 0 40 20 300 cm /P Do Q"
        val hex = content.bytes().joinToString("") { "%02x".format(it) } + ">"
        val run = byteArrayOf((content.length - 1).toByte()) + content.bytes() + byteArrayOf(-128)
        val ways =
            mapOf(
                "/Filter/FlateDecode" to MadePdf.deflate(content.bytes()),
                "/Filter[/Fl]" to MadePdf.deflate(content.bytes()),
                "/Filter/ASCIIHexDecode" to hex.bytes(),
                "/Filter[/ASCIIHexDecode/FlateDecode]/DecodeParms[null null]" to
                    (MadePdf.deflate(content.bytes()).joinToString("") { "%02X ".format(it) } + ">").bytes(),
                "/Filter/RunLengthDecode" to run,
                "/Filter/ASCII85Decode" to (ascii85(content.bytes()) + "~>").bytes(),
                "/Filter/LZWDecode" to lzw(content.bytes()),
                "/Filter/FlateDecode/DecodeParms<</Predictor 15/Columns 4>>" to MadePdf.deflate(rows(content.bytes())),
                "/Filter/FlateDecode/DecodeParms<</Predictor 2/Columns 8>>" to MadePdf.deflate(tiff(content.bytes())),
                // Cut off, but for the sum at the end nothing is missing.
                "/Filter/FlateDecode " to MadePdf.deflate(content.bytes()).let { it.copyOf(it.size - 4) },
            )
        for ((facts, bytes) in ways) {
            val made = MadePdf.pages(1).stream(30, facts, bytes)
            assertEquals(facts, listOf(Rect(20f, 60f, 70f, 100f)), pictures(made))
        }
        val parts = MadePdf.pages(1).put(10, "<</Type/Page/Parent 2 0 R/Contents[50 0 R 51 0 R 99 0 R 52 0 R]>>")
        parts.stream(50, "", "q 50 0 0 40 20").stream(51, "", "300 cm").stream(52, "", "/P Do Q")
        assertEquals(1, pictures(parts)?.size)
    }

    @Test(timeout = 60_000)
    fun `too much is not waited for`() {
        val endless =
            MadePdf.pages(1).stream(
                30,
                "/Filter[/FlateDecode/FlateDecode]",
                MadePdf.deflate(
                    MadePdf.deflate(
                        ByteArray(120 shl 20),
                    ),
                ),
            )
        assertNull(pictures(endless))
        // Each form draws the next one ten times.
        val many = MadePdf.pages(1) { "/F Do" }
        many.put(2, "<</Kids[10 0 R]/MediaBox[0 0 9 9]/Resources<</XObject<</F 100 0 R>>>>>>")
        for (one in 100..111) {
            many.stream(
                one,
                "/Subtype/Form/Resources<</XObject<</F ${one + 1} 0 R>>>>",
                "/F Do ".repeat(10),
            )
        }
        assertNull(pictures(many))
    }

    @Test
    fun `links stand where they are drawn, and say where they lead`() {
        val made =
            MadePdf.pages(3).apply {
                put(10, "<</Type/Page/Parent 2 0 R/Contents 30 0 R/Annots[70 0 R 71 0 R 72 0 R 73 0 R 74 0 R 99 0 R]>>")
                put(12, "<</Type/Page/Parent 2 0 R/Contents 32 0 R/Rotate 90>>")
                put(70, "<</Subtype/Link/Rect[70 340 20 300]/Dest[11 0 R/XYZ 0 350 null]>>")
                put(71, "<</Subtype/Link/Rect[0 0 10 10]/A<</S/GoTo/D[12 0 R/XYZ 30 10 0]>>>>")
                put(72, "<</Subtype/Link/Rect[0 0 10 10]/A<</S/URI/URI(https://example.com)>>>>")
                put(73, "<</Subtype/Link/Rect[0 0 10 10]/A<</S/Launch/F(x)>>>>")
                put(74, "<</Subtype/Text/Rect[0 0 10 10]/Dest[11 0 R/Fit]>>")
            }
        val expected =
            listOf(
                PageLink(Rect(20f, 60f, 70f, 100f), 1, 50f, null),
                PageLink(Rect(0f, 390f, 10f, 400f), 2, 30f, null),
                PageLink(Rect(0f, 390f, 10f, 400f), null, null, "https://example.com"),
            )
        made.table().pdf(folder.root)!!.use {
            assertEquals(expected, it.links(0))
            assertEquals(emptyList<PageLink>(), it.links(1))
            assertEquals(emptyList<PageLink>(), it.links(9))
        }
    }

    @Test
    fun `a page that is not there, and one packed in a way nobody knows`() {
        assertNull(pictures(MadePdf.pages(1), 1))
        assertNull(pictures(MadePdf.pages(1), -1))
        assertNull(pictures(MadePdf.pages(1).stream(30, "/Filter/Other", "x")))
        assertEquals(0, pictures(MadePdf.pages(1).put(10, "<</Type/Page/Parent 2 0 R>>"))?.size)
    }

    private fun ascii85(bytes: ByteArray): String {
        val out = StringBuilder()
        for (part in bytes.toList().chunked(4)) {
            var value = (part + List(4 - part.size) { 0 }).fold(0L) { sum, one -> sum * 256 + (one.toLong() and 0xFF) }
            val letters = CharArray(5)
            for (at in 4 downTo 0) {
                letters[at] = '!' + (value % 85).toInt()
                value /= 85
            }
            out.appendRange(letters, 0, part.size + 1)
        }
        return out.toString()
    }

    private fun rows(bytes: ByteArray): ByteArray {
        val out = ByteArrayOutputStream()
        var before = List(4) { 0 }
        bytes.map { it.toInt() and 0xFF }.chunked(4).forEachIndexed { at, part ->
            val row = part + List(4 - part.size) { 32 }
            val kind = at % 5
            out.write(kind)
            for (place in 0 until 4) {
                val left = if (place > 0) row[place - 1] else 0
                val corner = if (place > 0) before[place - 1] else 0
                val guess = left + before[place] - corner
                val near = listOf(left, before[place], corner).minBy { kotlin.math.abs(guess - it) }
                out.write(row[place] - listOf(0, left, before[place], (left + before[place]) / 2, near)[kind])
            }
            before = row
        }
        return out.toByteArray()
    }

    private fun tiff(bytes: ByteArray) =
        bytes
            .toList()
            .chunked(8)
            .flatMap { row -> row.mapIndexed { at, one -> if (at == 0) one else (one - row[at - 1]).toByte() } }
            .toByteArray()

    /** As in the standard, with the codes one bit longer a step early. */
    private fun lzw(bytes: ByteArray): ByteArray {
        val known = HashMap<String, Int>()
        for (one in 0 until 256) known[one.toChar().toString()] = one
        val out = StringBuilder()
        var bits = 9
        var next = 258

        fun put(code: Int) = out.append(code.toString(2).padStart(bits, '0'))
        put(256)
        var now = ""
        for (letter in String(bytes, Charsets.ISO_8859_1)) {
            if (now + letter in known) {
                now += letter
                continue
            }
            put(known.getValue(now))
            known[now + letter] = next++
            if (next + 1 > 1 shl bits) bits++
            now = letter.toString()
        }
        put(known.getValue(now))
        put(257)
        return out
            .toString()
            .chunked(8)
            .map { it.padEnd(8, '0').toInt(2).toByte() }
            .toByteArray()
    }
}
