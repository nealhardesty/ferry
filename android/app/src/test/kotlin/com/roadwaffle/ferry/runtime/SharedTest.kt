package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDateTime

class SharedTest {
    private val at = LocalDateTime.of(2026, 12, 29, 9, 5)

    private fun of(
        text: String,
        title: String? = null,
    ) = Shared.Words.of(text, title, at)

    @Test
    fun `text becomes a text file, named by its title or by when it came`() {
        assertEquals(Shared.Words("Shared text 2026-12-29 09.05.txt", "Bread, butter"), of("Bread, butter"))
        assertEquals("A list, for today.txt", of("Bread", "A list, for: today")?.name)
        assertNull(of("  \n"))
    }

    @Test
    fun `a link alone becomes a file that opens it`() {
        val link = of("https://example.com/a?b=1&c=2\n", null)
        assertEquals("example.com.webloc", link?.name)
        assertTrue(link?.text.orEmpty().contains("<string>https://example.com/a?b=1&amp;c=2</string>"))
        assertEquals("Look at this: https://example.com", of("Look at this: https://example.com")?.text)
    }

    @Test
    fun `a title cannot lead out of a folder`() {
        assertEquals("etc passwd.txt", of("x", "../../etc/passwd")?.name)
        assertEquals("Shared text 2026-12-29 09.05.txt", of("x", "..")?.name)
        assertTrue((of("x", "a".repeat(500))?.name?.length ?: 0) < 100)
    }
}
