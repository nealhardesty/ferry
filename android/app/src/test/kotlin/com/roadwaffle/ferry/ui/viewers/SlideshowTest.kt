package com.roadwaffle.ferry.ui.viewers

import com.roadwaffle.ferry.runtime.CoreFixture
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import java.io.File

/** What a slideshow shows, in which order, and for how long. */
class SlideshowTest : CoreFixture() {
    @Test
    fun `pictures and films are shown, and nothing else`() =
        runBlocking<Unit> {
            val folder = File(storage.root, "Trip").apply { mkdirs() }
            listOf("a.jpg", "b.mp4", "c.mp3", "d.pdf", "e.txt", "f.PNG").forEach { File(folder, it).writeText(it) }
            File(folder, "g.jpg").mkdirs()
            val request =
                BrowseRequest(places.phone().id, "Trip", null, null, BrowseMode.REFRESH, 0u, 100u)
            val shown = slidesOf(core.browse(request).items).map { it.name }
            assertEquals(listOf("a.jpg", "b.mp4", "f.PNG"), shown)
        }

    @Test
    fun `it goes round the ends`() {
        assertEquals(0, stepped(2, 1, 3))
        assertEquals(2, stepped(0, -1, 3))
        assertEquals(0, stepped(0, 1, 1))
        assertEquals(0, stepped(0, 1, 0))
    }

    @Test
    fun `the viewer passes what is no picture`() {
        val files = listOf("a.jpg", "b.pdf", "c.mp4", "d.png", "e.txt")
        assertEquals(3, nextPicture(files, "a.jpg"))
        assertEquals(0, nextPicture(files, "d.png"))
        assertNull(nextPicture(listOf("a.jpg", "b.pdf"), "a.jpg"))
    }

    @Test
    fun `the pace is kept, and what makes no sense is the usual`() =
        runBlocking<Unit> {
            assertEquals(4, SlideshowPace.read(core))
            SlideshowPace.keep(core, 15)
            assertEquals(15, SlideshowPace.read(core))
            listOf(null, "null", "3", "\"8\"", "{}").forEach { assertEquals(4, SlideshowPace.of(it)) }
        }
}
