package com.roadwaffle.ferry.ui.viewers.pdf.file

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.RandomAccessFile

class PdfExtractTest {
    @get:Rule val folder = TemporaryFolder()

    private fun taken(
        made: ByteArray,
        vararg pages: Int,
    ): ByteArray {
        val out = ByteArrayOutputStream()
        made.pdf(folder.root)!!.use { it.extract(pages.toList(), out) }
        return out.toByteArray()
    }

    private fun text(bytes: ByteArray) = String(bytes, Charsets.ISO_8859_1)

    /** Everything that is in it, by what it is. */
    private fun objects(bytes: ByteArray): List<Map<*, *>> {
        val file =
            java.io.File
                .createTempFile("taken", ".pdf", folder.root)
                .also { it.writeBytes(bytes) }
        return FileBytes(file).use { from ->
            val objects = PdfObjects(from, null)
            (1..2_000).mapNotNull { objects.get(PdfRef(it)).asFacts() }
        }
    }

    private fun links(bytes: ByteArray) = objects(bytes).filter { it["Subtype"].asName() == "Link" }

    private fun linked(vararg links: String) =
        MadePdf.pages(4).apply {
            put(
                1,
                "<</Type/Catalog/Pages 2 0 R/OpenAction 60 0 R/AA<</WC 60 0 R>>" +
                    "/Names<</Dests<</Names[(far)[13 0 R/XYZ 1 2 0](near)[10 0 R/Fit]]>>/JavaScript 61 0 R>>>>",
            )
            put(60, "<</S/JavaScript/JS(app.alert\\(1\\))>>")
            put(61, "<</Names[(x)60 0 R]>>")
            put(
                10,
                "<</Type/Page/Parent 2 0 R/Contents 30 0 R/AA<</O 60 0 R>>/Annots[${links.indices.joinToString(
                    " ",
                ) { "${70 + it} 0 R" }}]>>",
            )
            links.forEachIndexed {
                at,
                one,
                ->
                put(70 + at, "<</Type/Annot/Subtype/Link/Rect[0 0 9 9]/P 10 0 R/AA 60 0 R$one>>")
            }
        }

    @Test
    fun `pages are taken in the order asked for, with what they take over and nothing else`() {
        val made = MadePdf.pages(5) { "q ${it + 1} 0 0 10 0 0 cm /P Do Q" }
        made.put(11, "<</Type/Page/Parent 2 0 R/Contents 31 0 R/Rotate 90/CropBox[0 0 100 100]>>")
        for (bytes in listOf(made.table(), made.packed(), made.both())) {
            taken(bytes, 3, 1).pdf(folder.root)!!.use { file ->
                assertEquals(2, file.count)
                assertEquals(4f, file.pictures(0)!!.single().width)
                assertEquals(2f, file.pictures(1)!!.single().height)
            }
        }
        // The picture that both have is there once.
        assertEquals(1, objects(taken(made.table(), 3, 1)).count { it["Subtype"].asName() == "Image" })
    }

    @Test
    fun `a link leads to its page in the new document, and one to a page left out goes`() {
        val made =
            linked(
                "/Dest[12 0 R/XYZ 5 6.5 0]",
                "/A<</S/GoTo/D(far)>>",
                "/Dest(near)",
                "/A<</S/GoTo/D[11 0 R/Fit]>>",
                "/A<</S/URI/URI(https://example.com/a\\(b\\))/Next 60 0 R>>",
                "/A 60 0 R",
                "/A<</S/Launch/F(calc.exe)>>",
                "/A<</S/URI/URI(javascript:alert\\(1\\))>>",
                "/A<</S/GoToR/F(other.pdf)/D[0/Fit]>>",
                "/Dest(nowhere)",
            )
        val bytes = taken(made.table(), 2, 0)
        val text = text(bytes)
        for (gone in listOf(
            "JavaScript",
            "alert",
            "Launch",
            "calc",
            "GoToR",
            "OpenAction",
            "/AA",
            "nowhere",
            "/Next",
        )) {
            assertFalse(gone, gone in text)
        }
        val links = links(bytes)
        assertEquals(3, links.size)
        val page = { link: Map<*, *> -> (((link["A"] as Map<*, *>)["D"] as? List<*>)?.first() as? PdfRef)?.number }
        val kids = objects(bytes).first { it["Type"].asName() == "Pages" }["Kids"] as List<*>
        assertEquals(listOf(kids[0], kids[1], null), links.map { page(it)?.let(::PdfRef) })
        assertEquals(listOf(5L, 6.5, 0L), ((links[0]["A"] as Map<*, *>)["D"] as List<*>).drop(2))
        assertEquals("https://example.com/a(b)", ((links[2]["A"] as Map<*, *>)["URI"] as PdfText).words())
        assertTrue(links.all { it["P"] == kids[1] })
        // The last page, alone: nothing leads there, and nothing leads on.
        assertEquals(0, links(taken(made.packed(), 3)).size)
    }

    @Test
    fun `an action that hides in something else goes too`() {
        val made = linked("/Dest[10 0 R/Fit]/Border 62 0 R/Extra<</S 63 0 R/JS(x)>>")
        made.put(62, "[0 0 60 0 R]").put(63, "/JavaScript")
        val text = text(taken(made.table(), 0))
        assertFalse("alert" in text)
        assertFalse("/JS" in text)
    }

    @Test
    fun `only what a page uses of a list for all pages comes along`() {
        val made = MadePdf.pages(3) { "/P$it Do BT /F$it 9 Tf ET" }
        made.put(2, "<</Kids[10 0 R 11 0 R 12 0 R]/MediaBox[0 0 9 9]/Resources 40 0 R>>")
        made.put(40, "<</XObject<</P0 3 0 R/P1 41 0 R/P2 42 0 R>>/Font<</F0 43 0 R/F1 44 0 R/F2 44 0 R>>>>")
        made
            .stream(
                41,
                "/Subtype/Image/Width 1/Height 1",
                "second",
            ).stream(42, "/Subtype/Image/Width 1/Height 1", "third")
        made
            .put(
                43,
                "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
            ).put(44, "<</Type/Font/Subtype/Type1/BaseFont/Courier>>")
        val text = text(taken(made.table(), 1))
        assertTrue("second" in text && "Courier" in text)
        assertFalse("third" in text || "Helvetica" in text)
        // A form without things of its own draws with the page's: then all come along.
        made.stream(41, "/Subtype/Form/BBox[0 0 9 9]", "/P2 Do")
        assertTrue("third" in text(taken(made.table(), 1)))
    }

    @Test
    fun `a form that was filled in keeps its look and its words, and loses its scripts`() {
        val made =
            MadePdf.pages(2).apply {
                put(1, "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[50 0 R 53 0 R]/DA(/H 0 Tf)/CO[51 0 R]/XFA(x)>>>>")
                put(10, "<</Type/Page/Parent 2 0 R/Contents 30 0 R/Annots[51 0 R]>>")
                put(11, "<</Type/Page/Parent 2 0 R/Contents 31 0 R/Annots[52 0 R 53 0 R]>>")
                put(50, "<</T(person)/FT/Tx/V(Ann)/Kids[51 0 R 52 0 R]>>")
                put(
                    51,
                    "<</Subtype/Widget/T(name)/Parent 50 0 R/Rect[0 0 9 9]/AP<</N 54 0 R>>" +
                        "/AA<</K<</S/JavaScript/JS(run)>>>>>>",
                )
                put(52, "<</Subtype/Widget/T(again)/Parent 50 0 R/Rect[0 0 9 9]>>")
                put(53, "<</Subtype/Widget/T(sign)/FT/Sig/V<</ByteRange[0 1 2 3]>>/Rect[0 0 9 9]>>")
                stream(54, "/Subtype/Form/BBox[0 0 9 9]", "0 0 m")
            }
        val bytes = taken(made.table(), 0)
        val field = objects(bytes).single { it["Subtype"].asName() == "Widget" }
        assertEquals("person.name", (field["T"] as PdfText).words())
        assertEquals("Ann", (field["V"] as PdfText).words())
        assertNotNull(field["AP"])
        assertFalse("run" in text(bytes) || "again" in text(bytes) || "XFA" in text(bytes))
        assertTrue("/AcroForm" in text(bytes))
        assertFalse("ByteRange" in text(taken(made.table(), 1)))
    }

    @Test
    fun `a layer that is hidden stays hidden`() {
        val made =
            MadePdf.pages(2).apply {
                put(1, "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[50 0 R 51 0 R]/D<</OFF[50 0 R 51 0 R]>>>>>>")
                put(
                    10,
                    "<</Type/Page/Parent 2 0 R/Contents 30 0 R" +
                        "/Resources<</Properties<</L 50 0 R>>/XObject<</P 3 0 R>>>>>>",
                )
                put(50, "<</Type/OCG/Name(Draft)>>")
                put(51, "<</Type/OCG/Name(Other)>>")
            }
        val catalog = objects(taken(made.table(), 0)).single { it["Type"].asName() == "Catalog" }
        assertNotNull(catalog["OCProperties"])
        val text = text(taken(made.table(), 0))
        assertTrue("Draft" in text && "/OFF" in text)
        assertFalse("Other" in text)
        assertFalse("OCProperties" in text(taken(made.table(), 1)))
    }

    @Test
    fun `pages that are not there are refused`() {
        for (pages in listOf(listOf(), listOf(3), listOf(-1))) {
            try {
                MadePdf
                    .pages(3)
                    .table()
                    .pdf(folder.root)!!
                    .use { it.extract(pages, ByteArrayOutputStream()) }
                fail("$pages")
            } catch (_: IOException) {
                // As it should be.
            }
        }
    }

    @Test
    fun `it stops when it is told to, and when the file is closed`() {
        val file = MadePdf.pages(3).table().pdf(folder.root)!!
        Thread.currentThread().interrupt()
        try {
            file.extract(listOf(0), ByteArrayOutputStream())
            fail("interrupted")
        } catch (_: java.io.InterruptedIOException) {
            // As it should be.
        }
        file.close()
        try {
            file.extract(listOf(1), ByteArrayOutputStream())
            fail("closed")
        } catch (_: IOException) {
            // As it should be.
        }
    }

    @Test(timeout = 60_000)
    fun `of a file larger than memory only what is asked for is read`() {
        val made = MadePdf.pages(2).table()
        val text = text(made)
        val file = java.io.File(folder.root, "large.pdf")
        // Empty in the middle, so that it takes no room on the disk.
        val gap = 3L * 1024 * 1024 * 1024
        RandomAccessFile(file, "rw").use { out ->
            out.write(made)
            out.seek(gap)
            val moved = "90 0 obj<</Length 3>>stream\nend\nendstream endobj\n".bytes()
            out.write(moved)
            val start = text.substringAfter("startxref\n").substringBefore('\n')
            val end =
                "xref\n90 1\n$gap 00000 n \n" +
                    "trailer<</Size 91/Root 1 0 R/Prev $start>>\nstartxref\n${gap + moved.size}\n%%EOF"

            out.write(end.bytes())
        }
        PdfFile.open(file, null)!!.use {
            assertEquals(1, it.pictures(1)?.size)
            val out = ByteArrayOutputStream()
            it.extract(listOf(1), out)
            assertTrue(out.size() < 2_000)
        }
    }
}
