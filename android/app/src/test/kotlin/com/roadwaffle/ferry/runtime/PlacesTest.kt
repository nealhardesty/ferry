package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.ferry_ffi.RunProgress

class PlacesTest {
    @Test
    fun `a folder's name holds nothing a phone cannot store`() {
        assertEquals("a-b-c", FolderNames.safe("a/b:c"))
        assertEquals("name", FolderNames.safe(" name. "))
        assertEquals("Sync", FolderNames.safe("  "))
    }

    @Test
    fun `a taken name gets a number`() {
        val taken = setOf("Photos", "Photos 2")
        assertEquals("Photos 3", FolderNames.free("Photos") { it in taken })
        assertEquals("Music", FolderNames.free("Music") { it in taken })
    }

    @Test
    fun `progress never goes back, and there is none before the plan`() {
        fun progress(
            planned: ULong,
            done: ULong,
            bytes: ULong,
            total: ULong,
        ) = RunProgress(planned, 0u, done, 0u, 0u, total, bytes)
        val start = LiveRun(1)
        assertNull(start.with(progress(0u, 0u, 0u, 0u)).fraction)
        val half = start.with(progress(4u, 2u, 50u, 100u))
        assertEquals(0.5f, half.fraction)
        // The second folder's plan arrives and there is more to do.
        assertEquals(0.5f, half.with(progress(8u, 2u, 50u, 400u)).fraction)
        assertEquals(1f, half.with(progress(4u, 4u, 500u, 100u)).fraction)
    }
}
