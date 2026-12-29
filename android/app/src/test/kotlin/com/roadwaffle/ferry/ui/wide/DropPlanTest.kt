package com.roadwaffle.ferry.ui.wide

import com.roadwaffle.ferry.runtime.Selection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DropPlanTest {
    private fun drop(
        vararg paths: String,
        onto: String,
        location: Long = 1,
    ) = DropPlan.of(Selection(1, paths.toList()), Place.Folder(location, onto))

    @Test
    fun `within a location things move, and to another they are copied`() {
        assertTrue(checkNotNull(drop("a/one.txt", onto = "b")).moves)
        assertFalse(checkNotNull(drop("a/one.txt", onto = "b", location = 2)).moves)
        // The same path in another location is another folder.
        assertFalse(checkNotNull(drop("a/one.txt", onto = "a", location = 2)).moves)
    }

    @Test
    fun `nothing is put where it is, onto itself or into itself`() {
        assertNull(drop("a/one.txt", onto = "a"))
        assertNull(drop("one.txt", onto = ""))
        assertNull(drop("a", onto = "a"))
        assertNull(drop("a", onto = "a/b/c"))
        // A name that only begins the same is another folder.
        assertEquals(listOf("a"), drop("a", onto = "ab")?.what?.paths)
    }

    @Test
    fun `what cannot go there stays, and the rest goes`() {
        assertEquals(listOf("a/one.txt"), drop("a/one.txt", "b", "b/two.txt", "a/one.txt", onto = "b")?.what?.paths)
    }
}
