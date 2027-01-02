package com.roadwaffle.ferry.ui.editor

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TextSearchTest {
    @Test(timeout = 30_000)
    fun `matches are found in any case, in order, and never overlap`() {
        val found = TextSearch.find("Tea tea TEAtea aaa", "tea")
        assertEquals(listOf(0, 4, 8, 11), (0 until found.size).map(found::start))
        assertEquals(1, TextSearch.find("aaa", "aa").size)
        assertEquals(0, TextSearch.find("tea", "").size)
    }

    @Test(timeout = 30_000)
    fun `next goes on from the cursor and begins again after the last`() {
        val found = TextSearch.find("x..x..x", "x")
        assertEquals(1, found.next(1))
        assertEquals(0, found.next(7))
        assertEquals(2, found.previous(0))
        assertEquals(0, found.previous(3))
        assertEquals(1, found.indexOf(3, 4))
        assertNull(found.indexOf(3, 5))
        assertNull(TextSearch.find("abc", "x").next(0))
    }

    @Test(timeout = 30_000)
    fun `replacing all leaves the rest, and takes what it is given as it is`() {
        assertEquals("\$1 and \$1.", TextSearch.replaceAll("Cat and cat.", "cat", "\$1"))
        assertEquals("catcat", TextSearch.replaceAll("aa", "a", "cat"))
        assertEquals("same", TextSearch.replaceAll("same", "", "x"))
    }
}
