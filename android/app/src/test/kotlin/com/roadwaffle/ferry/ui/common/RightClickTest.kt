package com.roadwaffle.ferry.ui.common

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RightClickTest {
    @Test
    fun `a menu stands where the mouse asked for it, once and only then`() {
        RightClicked.put(Offset(4f, 8f), now = 1_000)
        assertEquals(Offset(4f, 8f), RightClicked.take(now = 1_100))
        assertNull(RightClicked.take(now = 1_100))
        // Opened by its button later: the click before it was for something else.
        RightClicked.put(Offset(4f, 8f), now = 1_000)
        assertNull(RightClicked.take(now = 2_000))
    }
}
