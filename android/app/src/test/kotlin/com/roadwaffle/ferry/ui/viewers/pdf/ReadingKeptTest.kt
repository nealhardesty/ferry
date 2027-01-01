package com.roadwaffle.ferry.ui.viewers.pdf

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.runtime.Keys
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.ReadingLayout
import uniffi.ferry_ffi.ReadingPlace
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** What is kept of a document that is read, with the real core: its place, the options, and the pictures. */
class ReadingKeptTest : CoreFixture() {
    private fun place(
        page: Int,
        seen: Int = page,
    ) = ReadingPlace(ReadingLayout.SINGLE, page.toUInt(), false, false, false, 12u, seen.toUInt())

    private suspend fun until(what: suspend () -> Boolean) = withTimeout(20.seconds) { while (!what()) delay(20) }

    private fun caches() = ReadingCaches(core, events, scope, folders.caches)

    private fun ReadingCaches.put(of: ItemPlace) = file(of).apply { parentFile?.mkdirs() }.writeText("a picture")

    @Test
    fun `the last place said is the one that stays, and a choice among them is kept as one`() =
        runBlocking {
            val phone = places.phone().id
            val keeper = PdfKeeper(core, { scope.launch { it() } }, phone, "book.pdf")
            for (page in 0..9) keeper.keep(place(page), chosen = page == 4)
            keeper.settled()
            assertEquals(9u, core.readingPlace(phone, "book.pdf").page)
            assertEquals(ReadingLayout.SINGLE, core.readingPlace(phone, "another.pdf").layout)
        }

    @Test
    fun `a document is listed once begun, and not once its end was on screen`() =
        runBlocking {
            val phone = places.phone().id
            val keeper = PdfKeeper(core, { scope.launch { it() } }, phone, "book.pdf")

            suspend fun listed(now: ReadingPlace): Boolean {
                keeper.keep(now, chosen = false)
                keeper.settled()
                return core.readingUnderWay(ReadingCaches.LISTED).isNotEmpty()
            }
            assertFalse(listed(place(0)))
            assertTrue(listed(place(4)))
            // Two pages side by side: the second is the last one.
            assertFalse(listed(place(10, seen = 11)))
            assertTrue(listed(place(3)))
        }

    @Test
    fun `a picture stays for as long as its document is listed`() =
        runBlocking {
            val phone = places.phone().id
            val here = ItemPlace(phone, "book.pdf")
            val other = ItemPlace(phone, "other.pdf")
            core.setReadingPlace(phone, here.path, place(4), false)
            val caches = caches()
            caches.put(here)
            caches.put(other)
            caches.sweep()
            assertTrue(caches.file(here).exists())
            assertFalse(caches.file(other).exists())
            core.removeReadingUnderWay(phone, here.path)
            caches.sweep()
            assertFalse(caches.file(here).exists())
            core.setReadingPlace(phone, here.path, place(4), false)
            caches.put(here)
            // Read to its end.
            core.setReadingPlace(phone, here.path, place(11), false)
            caches.sweep()
            assertFalse(caches.file(here).exists())
            core.setReadingPlace(phone, here.path, place(4), false)
            // Its page is remembered all the same.
            assertEquals(4u, core.readingPlace(phone, here.path).page)
        }

    @Test
    fun `switching Recents or Continue Reading off removes the pictures by itself`() =
        runBlocking {
            val phone = places.phone().id
            val here = ItemPlace(phone, "book.pdf")
            core.setReadingPlace(phone, here.path, place(4), false)
            val caches = caches().also { it.begin() }
            // Begun once it has heard of something: until then a change could come too early.
            for (key in listOf("recents.enabled", Keys.CONTINUE_READING)) {
                core.setSettingBool(key, true)
                core.setReadingPlace(phone, here.path, place(4), false)
                delay(500)
                caches.put(here)
                core.setSettingBool(key, false)
                until { !caches.file(here).exists() }
                core.setSettingBool(key, true)
            }
        }

    @Test
    fun `the picture of a document that Ferry deletes goes by itself`() =
        runBlocking {
            val folder = File(storage.root, "Shelf").apply { mkdirs() }
            File(folder, "book.pdf").writeText("pages")
            val phone = places.phone().id
            val here = ItemPlace(phone, "Shelf/book.pdf")
            core.setReadingPlace(phone, here.path, place(4), false)
            val caches = caches().also { it.begin() }
            delay(300)
            caches.put(here)
            core.queueDelete(phone, listOf(here.path))
            until { !caches.file(here).exists() }
        }

    @Test
    fun `the name of a picture says nothing of the file`() {
        val name = ReadingCaches.name(ItemPlace(1, "Letters/to my doctor.pdf"))
        assertEquals(64, name.length)
        assertTrue(name.all { it in "0123456789abcdef" })
        assertFalse(name == ReadingCaches.name(ItemPlace(2, "Letters/to my doctor.pdf")))
    }

    @Test
    fun `the options are read back as they were chosen, and the speed has its ends`() =
        runBlocking {
            val options = ReadingOptions(core, scope)
            for (paper in ReadingPaper.entries) options.choose(paper)
            options.choose(ReadingPaper.GRAY)
            options.tapEdges(false)
            repeat(60) { options.faster() }
            assertEquals(ReadingOptions.SPEEDS.last, options.scrollSpeed)
            until { core.settingInt("reading.scroll_speed") == 200L }
            val again = ReadingOptions(core, scope)
            again.load()
            assertEquals(ReadingPaper.GRAY, again.paper)
            assertFalse(again.tapsEdges)
            assertEquals("gray", core.settingText("reading.paper"))
            repeat(60) { again.slower() }
            assertEquals(ReadingOptions.SPEEDS.first, again.scrollSpeed)
            core.setSettingText("reading.paper", "papyrus")
            again.load()
            assertEquals(ReadingPaper.WHITE, again.paper)
        }
}
