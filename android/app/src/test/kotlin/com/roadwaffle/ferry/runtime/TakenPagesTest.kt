package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.viewers.pdf.file.MadePdf
import com.roadwaffle.ferry.ui.viewers.pdf.file.PdfFile
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.ferry_ffi.FerryException
import java.io.File

/** Pages that were taken out of a PDF go through the core, and never over a file (SPEC §22.10). */
class TakenPagesTest : CoreFixture() {
    private val cache by lazy { File(folders.caches, "ops/pages") }

    @Test
    fun `they are saved beside the document, and nothing stays behind`() =
        runBlocking {
            val taken = TakenPages(core, cache, scope)
            val folder = File(storage.root, "Books").apply { mkdirs() }
            val book = File(folder, "Book.pdf").apply { writeBytes(MadePdf.pages(3).table()) }
            PdfFile.open(book, null)!!.use { file ->
                taken.save(file, listOf(2, 0), places.phone().id, "Books", "Book p3.pdf")
            }
            PdfFile.open(File(folder, "Book p3.pdf"), null)!!.use { assertEquals(2, it.count) }
            assertTrue(cache.list().orEmpty().isEmpty())
        }

    @Test
    fun `a name that is taken is refused, and the file there stays as it was`() =
        runBlocking {
            val taken = TakenPages(core, cache, scope)
            val there = File(storage.root, "a.pdf").apply { writeText("mine") }
            val book = File(storage.root, "Book.pdf").apply { writeBytes(MadePdf.pages(1).table()) }
            PdfFile.open(book, null)!!.use { file ->
                try {
                    taken.save(file, listOf(0), places.phone().id, "", "a.pdf")
                    fail("it was written over")
                } catch (refused: FerryException.Conflict) {
                    assertEquals("files.exists", refused.detail().code)
                }
            }
            assertArrayEquals("mine".toByteArray(), there.readBytes())
            assertTrue(cache.list().orEmpty().isEmpty())
        }

    @Test
    fun `a copied picture takes the place of the last one, in a vault or not`() =
        runBlocking {
            val taken = TakenPages(core, cache, scope)
            val one = taken.picture(isPrivate = false) { it.writeText("one") }
            val two = taken.picture(isPrivate = true) { it.writeText("two") }
            assertFalse(one.exists())
            assertEquals("two", two.readText())
        }
}
