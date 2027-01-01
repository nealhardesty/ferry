package com.roadwaffle.ferry.ui.viewers.pdf.file

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.util.Random

class PdfStructureTest {
    @get:Rule val folder = TemporaryFolder()

    private val chapters = listOf(Chapter("One", 0, 0), Chapter("Inside", 1, 1), Chapter("Two", 2, 0))

    private fun book() =
        MadePdf.pages(3).apply {
            put(1, "<</Type/Catalog/Pages 2 0 R/Outlines 4 0 R>>")
            put(4, "<</First 5 0 R/Last 7 0 R>>")
            put(5, "<</Title(One)/Dest[10 0 R/Fit]/Next 7 0 R/First 6 0 R>>")
            put(6, "<</Title(Inside)/Dest[11 0 R/Fit]>>")
            put(7, "<</Title(Two)/Dest[12 0 R/Fit]>>")
        }

    private fun check(
        what: String,
        bytes: ByteArray,
    ) {
        val file = bytes.pdf(folder.root)
        assertNotNull(what, file)
        file!!.use {
            assertEquals(what, 3, it.count)
            assertEquals(what, chapters, it.chapters())
            assertEquals(what, 1, it.pictures(2)?.size)
        }
    }

    @Test
    fun `places in a table, in a stream, and in both`() {
        check("table", book().table())
        check("packed", book().packed())
        check("both", book().both())
    }

    @Test
    fun `a head that stands further on, with places counted from it and from the beginning`() {
        val junk = "HTTP/1.1 200 OK\r\n\r\n".bytes()
        for (bytes in listOf(book().table(), book().packed(), book().both())) check("from the head", junk + bytes)
        val fromStart = book().table().let { String(it, Charsets.ISO_8859_1) }
        val shifted =
            Regex(
                "(\\d{10}) 00000 n",
            ).replace(fromStart) { "%010d 00000 n".format(it.groupValues[1].toInt() + junk.size) }
        val start = shifted.substringAfter("startxref\n").substringBefore('\n')
        check(
            "from the start",
            junk + shifted.replace("startxref\n$start", "startxref\n${start.toInt() + junk.size}").bytes(),
        )
    }

    @Test
    fun `the newest of an object counts`() {
        val bytes = MadePdf.update(book().table(), mapOf(7 to "<</Title(Newer)/Dest[11 0 R/Fit]>>"), 40)
        val twice = MadePdf.update(bytes, mapOf(5 to "<</Title(First)/Dest[10 0 R/Fit]/Next 7 0 R>>"), 40)
        assertEquals(
            listOf("First", "Newer"),
            twice.pdf(folder.root)!!.use { file ->
                file.chapters().map { it.title }
            },
        )
        // And when nothing says where anything is.
        val lost =
            String(
                twice,
                Charsets.ISO_8859_1,
            ).replace("startxref", "startxxxx").replace("xref\n", "xxxx\n").bytes()
        assertEquals(listOf("First", "Newer"), lost.pdf(folder.root)!!.use { file -> file.chapters().map { it.title } })
    }

    @Test
    fun `a list of places that is wrong, missing or cut off`() {
        val table = String(book().table(), Charsets.ISO_8859_1)
        val packed = String(book().packed(), Charsets.ISO_8859_1)
        check("no start", table.replace("startxref", "start").bytes())
        check("a wrong start", table.replace(Regex("startxref\n\\d+"), "startxref\n17").bytes())
        check("all places wrong", table.replace(Regex("(\\d{9})(\\d) 00000 n"), "$1${0} 00000 n").bytes())
        check("one place wrong", table.replaceFirst(Regex("\n6 1\n\\d{10}"), "\n6 1\n0000000012").bytes())
        check("cut off", table.substringBefore("xref\n").bytes())
        check("cut off, and packed", packed.substringBeforeLast("startxref").substringBeforeLast(" 0 obj").bytes())
        check("other line ends", table.replace("endobj\n", "endobj\r\n").bytes())
        check("length missing", table.replace(Regex("/Length \\d+"), "").bytes())
        check("length wrong", table.replace(Regex("/Length \\d+"), "/Length 3").bytes())
        check("length elsewhere", table.replace(Regex("/Length \\d+"), "/Length 99 0 R").bytes())
    }

    @Test
    fun `chapters by every kind of place and every kind of letters`() {
        val made =
            MadePdf.pages(4).apply {
                put(1, "<</Type/Catalog/Pages 2 0 R/Outlines 4 0 R/Dests<</old[11 0 R/Fit]>>/Names<</Dests 20 0 R>>>>")
                put(4, "<</First 5 0 R>>")
                put(5, "<</Title<FEFF00C400620020201C0041201D>/A<</S/GoTo/D(new)>>/Next 6 0 R>>")
                put(6, "<</Title<EFBBBFC3A420E282AC>/Dest/old/Next 7 0 R>>")
                put(7, "<</Title(\\204 a\\n  \\(b\\))/Dest 3/Next 8 0 R/First 22 0 R>>")
                put(8, "<</Title(Web)/A<</S/URI/URI(https://example.com)>>/Next 9 0 R>>")
                put(9, "<</Title(By number)/Dest[3/XYZ null null 0]/Next 5 0 R>>")
                put(20, "<</Kids[21 0 R 20 0 R]>>")
                put(21, "<</Limits[(a)(z)]/Names[(a)[10 0 R/Fit](new)<</D[12 0 R/XYZ 0 9 0]>>]>>")
                put(22, "<</Title(Deeper)/Dest[13 0 R/Fit]>>")
            }
        for (bytes in listOf(made.table(), made.packed())) {
            val expected =
                listOf(
                    Chapter("Äb “A”", 2, 0),
                    Chapter("ä €", 1, 0),
                    // It leads nowhere itself, so to what is in it.
                    Chapter("— a (b)", 3, 0),
                    Chapter("Deeper", 3, 1),
                    Chapter("By number", 3, 0),
                )
            assertEquals(expected, bytes.pdf(folder.root)!!.use(PdfFile::chapters))
        }
    }

    @Test
    fun `a file that is none, and one without pages`() {
        assertNull(ByteArray(0).pdf(folder.root))
        assertNull("Just words".bytes().pdf(folder.root))
        assertNull(MadePdf().put(1, "<</Type/Catalog>>").table().pdf(folder.root))
        assertNull(
            MadePdf()
                .put(1, "<</Type/Catalog/Pages 2 0 R>>")
                .put(2, "<</Kids[]>>")
                .table()
                .pdf(folder.root),
        )
        assertNull(PdfFile.open(java.io.File(folder.root, "nothing"), null))
    }

    @Test
    fun `after it was closed it knows nothing, and does not fail`() {
        val file = book().table().pdf(folder.root)!!
        file.close()
        assertEquals(emptyList<Chapter>(), file.chapters())
        assertNull(file.pictures(0))
    }

    @Test(timeout = 60_000)
    fun `what goes round or never ends is left`() {
        val rings =
            MadePdf.pages(2).apply {
                put(1, "<</Type/Catalog/Pages 2 0 R/Outlines 4 0 R/Names<</Dests 20 0 R>>/Dests 1 0 R>>")
                put(2, "<</Kids[2 0 R 10 0 R 21 0 R 11 0 R]/MediaBox[0 0 9 9]>>")
                put(4, "<</First 5 0 R>>")
                put(5, "<</Title(Ring)/Dest(x)/First 5 0 R/Next 5 0 R>>")
                put(20, "<</Kids[20 0 R 20 0 R]/Names[(x)(y)(y)(x)]>>")
                put(21, "<</Kids[2 0 R 21 0 R]>>")
                put(22, "22 0 R")
                put(23, "<</Length 23 0 R>>stream\nendstream")
            }
        assertEquals(2, rings.table().pdf(folder.root)!!.use { it.chapters().size + it.count })
        val table = String(book().table(), Charsets.ISO_8859_1)
        val start = table.substringAfter("startxref\n").substringBefore('\n')
        check("a ring of tables", table.replace("trailer\n<<", "trailer\n<</Prev $start/XRefStm $start").bytes())
        for (deep in listOf(
            "[",
            "<</A",
            "(",
            "1 0 obj[",
            "1 0 obj(",
            "<",
            "/",
            "%",
            "9",
            "stream\n",
            "1 0 obj<<>>stream ",
        )) {
            val bytes = (table.substringBefore("xref\n") + "99 0 obj" + deep.repeat(300_000)).bytes()
            bytes.pdf(folder.root)?.close()
        }
        // Each length is the object after it.
        val chain = MadePdf.pages(1)
        for (one in 100 until 20_000) chain.put(one, "<</Length ${one + 1} 0 R>>stream\n\nendstream")
        chain.put(10, "<</Type/Page/Parent 2 0 R/Contents 100 0 R>>")
        assertEquals(0, chain.table().pdf(folder.root)!!.use { it.pictures(0)?.size })
    }

    @Test(timeout = 120_000)
    fun `a damaged file never breaks anything`() {
        val whole =
            listOf(book().table(), book().packed(), book().both()) +
                listOf("r3-rc4-128", "r6-aes-256").map { PdfLockTest.file(it) }
        val random = Random(22)
        var opened = 0
        repeat(1_500) { turn ->
            val bytes = whole[turn % whole.size].copyOf()
            repeat(1 + random.nextInt(12)) { bytes[random.nextInt(bytes.size)] = random.nextInt(256).toByte() }
            val cut = if (turn % 7 == 0) bytes.copyOf(random.nextInt(bytes.size)) else bytes
            cut.pdf(folder.root, "reader")?.use { file ->
                opened++
                file.chapters()
                repeat(minOf(file.count, 4)) { file.pictures(it) }
                try {
                    file.extract(listOf(0), java.io.ByteArrayOutputStream())
                } catch (_: java.io.IOException) {
                    // It may be refused, but in no other way.
                }
            }
            folder.root.listFiles()?.forEach { it.delete() }
        }
        assertTrue("$opened", opened > 500)
    }
}
