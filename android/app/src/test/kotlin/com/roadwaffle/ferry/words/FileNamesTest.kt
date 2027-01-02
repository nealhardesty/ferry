package com.roadwaffle.ferry.words

import org.junit.Assert.assertEquals
import org.junit.Test

class FileNamesTest {
    @Test
    fun `only the name is marked, and not its ending`() {
        assertEquals("notes" to ".md", FileNames.split("notes.md"))
        assertEquals("a.tar" to ".gz", FileNames.split("a.tar.gz"))
        assertEquals(".hidden" to "", FileNames.split(".hidden"))
        assertEquals("New Folder" to "", FileNames.split("New Folder"))
    }

    @Test
    fun `the next free name has its number before the ending`() {
        val taken = setOf("Pasted Text.txt", "Pasted Text 2.txt", "New Folder")
        assertEquals("Pasted Text 3.txt", FileNames.free("Pasted Text.txt") { it in taken })
        assertEquals("New Folder 2", FileNames.free("New Folder") { it in taken })
        assertEquals("else.txt", FileNames.free("else.txt") { it in taken })
    }

    @Test
    fun `a name that cannot be used says why`() {
        val taken = setOf("there.txt")
        assertEquals(FileNames.Fault.EMPTY, FileNames.fault("  ", taken))
        assertEquals(FileNames.Fault.SLASH, FileNames.fault("a/b", taken))
        assertEquals(FileNames.Fault.DOTS, FileNames.fault("..", taken))
        assertEquals(FileNames.Fault.TAKEN, FileNames.fault("there.txt ", taken))
        assertEquals(null, FileNames.fault("There.txt", taken))
        assertEquals("another case of its own name", null, FileNames.fault("A.txt", setOf("A.txt"), old = "a.txt"))
    }
}
