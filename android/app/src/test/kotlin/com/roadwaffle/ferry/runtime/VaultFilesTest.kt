package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Test

class VaultFilesTest {
    @Test
    fun `reading is told once a minute at most, and more often to a vault that locks sooner`() {
        assertEquals(60_000L, betweenUses(null))
        assertEquals(60_000L, betweenUses(0u))
        assertEquals(60_000L, betweenUses(600u))
        assertEquals(6_000L, betweenUses(60u))
    }
}
