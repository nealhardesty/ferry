package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.ui.transfers.Placing
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class FolderDeedsTest {
    @Test
    fun `a favorite moves one place at a time, and not past the ends`() {
        assertEquals(listOf(2L, 1L, 3L), moved(listOf(1, 2, 3), 2, -1))
        assertEquals(listOf(1L, 3L, 2L), moved(listOf(1, 2, 3), 2, 1))
        assertEquals(null, moved(listOf(1, 2, 3), 1, -1))
        assertEquals(null, moved(listOf(1, 2, 3), 3, 1))
        assertEquals(null, moved(listOf(1, 2, 3), 9, 1))
    }

    @Test
    fun `a folder goes neither into itself nor to where it is`() {
        val picked = Selection(1, listOf("Trips/2026"))
        val move = Placing(picked, moves = true)
        assertEquals(R.string.destination_itself, move.refused(1, "Trips/2026"))
        assertEquals(R.string.destination_itself, move.refused(1, "Trips/2026/May"))
        assertEquals(null, move.refused(1, "Trips/2026 old"))
        assertEquals(R.string.destination_same, move.refused(1, "Trips"))
        assertEquals("a copy beside it gets another name", null, Placing(picked).refused(1, "Trips"))
        assertEquals("another place", null, move.refused(2, "Trips/2026"))
        assertEquals("from another app", null, Placing(null).refused(1, "Trips"))
    }

    @Test
    fun `pasted words become one file with a free name, and nothing is made of none`() {
        val made = Pasted.text("hello", "Pasted Text.txt", setOf("Pasted Text.txt")).single()
        assertEquals("Pasted Text 2.txt", made.name)
        assertEquals("hello", made.text)
        assertTrue(Pasted.text(" \n", "Pasted Text.txt", emptySet()).isEmpty())
    }
}
