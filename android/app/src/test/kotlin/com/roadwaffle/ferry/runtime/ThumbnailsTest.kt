package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** SPEC §9.6: which files are asked about, and how large what is made of them is. */
class ThumbnailsTest {
    @Test
    fun `a picture, a film and a PDF are drawn, by the end of their names`() {
        assertEquals(Drawn.PICTURE, Drawn.of("Holiday/IMG_1.JPG"))
        assertEquals(Drawn.PICTURE, Drawn.of("a.heic"))
        assertEquals(Drawn.FILM, Drawn.of("a.b/clip.mp4"))
        assertEquals(Drawn.PDF, Drawn.of("paper.pdf"))
        assertNull(Drawn.of("letter.docx"))
        assertNull(Drawn.of("photos.jpg/readme"))
        assertNull(Drawn.of("jpg"))
    }

    @Test
    fun `a thumbnail keeps its shape and is never larger than what it is of`() {
        assertEquals(256 to 192, fitted(4000, 3000, 256))
        assertEquals(192 to 256, fitted(3000, 4000, 256))
        assertEquals(40 to 30, fitted(40, 30, 256))
        assertEquals(256 to 1, fitted(90_000, 10, 256))
        assertEquals(0 to 0, fitted(0, 0, 256))
    }

    @Test
    fun `what is shown fills its square, and no more of it is kept`() {
        assertEquals(133 to 100, filling(1024, 768, 100))
        assertEquals(100 to 222, filling(461, 1024, 100))
        assertEquals(40 to 30, filling(40, 30, 100))
    }
}
