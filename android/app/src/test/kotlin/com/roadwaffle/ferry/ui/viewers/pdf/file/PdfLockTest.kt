package com.roadwaffle.ferry.ui.viewers.pdf.file

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream

/**
 * Documents with a password. They were made with qpdf, so that not only what Ferry would write itself is read:
 * "reader" opens them, "author" too, and the reader may neither print nor copy.
 */
class PdfLockTest {
    @get:Rule val folder = TemporaryFolder()

    private val all =
        listOf(
            "r2-rc4-40",
            "r3-rc4-128",
            "r4-rc4-128",
            "r4-aes-128",
            "r4-aes-128-open-metadata",
            "r5-aes-256",
            "r6-aes-256",
        )

    @Test
    fun `each kind of lock opens with both passwords, and with no other`() {
        for (name in all) {
            for (password in listOf("reader", "author")) {
                val file = file(name).pdf(folder.root, password)
                assertNotNull("$name, $password", file)
                file!!.use {
                    assertEquals(name, listOf(Chapter("Erstes", 0, 0), Chapter("Zweites", 1, 0)), it.chapters())
                    assertEquals(name, 1, it.pictures(1)?.size)
                    val wanted =
                        if (password ==
                            "author"
                        ) {
                            PdfRights.ALL
                        } else {
                            PdfRights(copy = false, print = false, assemble = false)
                        }
                    assertEquals("$name, $password", wanted, it.rights)
                }
            }
            for (password in listOf(
                null,
                "",
                "Reader",
                "é",
                "日本",
            )) {
                assertNull("$name, $password", file(name).pdf(folder.root, password))
            }
        }
    }

    @Test
    fun `one that opens without a password still says what is allowed`() {
        for (password in listOf(null, "whatever")) {
            val file = file("r6-no-password").pdf(folder.root, password)!!
            file.use {
                assertEquals(2, it.chapters().size)
                assertEquals(PdfRights(copy = false, print = true, assemble = false), it.rights)
            }
        }
    }

    @Test
    fun `a password with other letters`() {
        for (name in listOf("r3-letters", "r6-letters")) {
            file(name).pdf(folder.root, "Größe€").use { assertNotNull(name, it) }
        }
    }

    @Test
    fun `what is taken out of it has no password`() {
        for (name in all) {
            val out = ByteArrayOutputStream()
            file(name).pdf(folder.root, "reader")!!.use { it.extract(listOf(1), out) }
            val made = out.toByteArray()
            assertTrue(name, "/Encrypt" !in String(made, Charsets.ISO_8859_1))
            made.pdf(folder.root)!!.use {
                assertEquals(name, 1, it.count)
                assertEquals(name, 1, it.pictures(0)?.size)
                assertEquals(name, PdfRights.ALL, it.rights)
            }
        }
    }

    companion object {
        fun file(name: String): ByteArray =
            checkNotNull(PdfLockTest::class.java.getResourceAsStream("/pdf/$name.pdf")) { name }.use { it.readBytes() }
    }
}
