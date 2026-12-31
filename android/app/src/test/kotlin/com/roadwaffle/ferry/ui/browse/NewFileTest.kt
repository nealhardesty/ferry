package com.roadwaffle.ferry.ui.browse

import org.junit.Assert.assertEquals
import org.junit.Test

class NewFileTest {
    @Test
    fun `a new file takes the first name that is free, whatever its letters`() {
        assertEquals("Untitled.md", firstFree("Untitled", "md", emptySet()))
        assertEquals("Untitled 2.md", firstFree("Untitled", "md", setOf("untitled.MD")))
        assertEquals(
            "Untitled 3.md",
            firstFree("Untitled", "md", setOf("Untitled.md", "Untitled 2.md", "Untitled 4.md")),
        )
        assertEquals("Untitled.md", firstFree("Untitled", "md", setOf("Untitled.txt")))
    }
}
