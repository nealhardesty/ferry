package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.viewers.Viewer
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class EditorEntriesTest : CoreFixture() {
    @Test(timeout = 30_000)
    fun `notes begin with the name of the document, and those that are there are left alone`() =
        runBlocking {
            val phone = places.phone().id
            File(storage.root, "Books").mkdirs()
            assertEquals("Books/My Lease notes.md", core.notesOn(phone, "Books/My Lease.pdf"))
            val notes = File(storage.root, "Books/My Lease notes.md")
            assertEquals("# My Lease\n\n", notes.readText())
            notes.writeText("# Mine")
            assertEquals("Books/My Lease notes.md", core.notesOn(phone, "Books/My Lease.pdf"))
            assertEquals("# Mine", notes.readText())
            assertEquals("a notes.md", notesPath("a.pdf"))
        }

    @Test(timeout = 30_000)
    fun `text of many kinds is shown in Ferry, also where a name has no ending`() {
        val shown =
            "a.kt b.YAML c.env d.tsx e.scss f.diff g.plist Makefile Dockerfile docs/LICENSE .gitignore page.html a.svg r.md"
        for (name in shown.split(' ')) assertTrue(name, Viewer.of(name)?.isText == true)
        for (name in listOf("a.jpg", "a.pdf")) assertFalse(name, Viewer.of(name)?.isText == true)
        assertNull(Viewer.of("a.bin"))
    }

    @Test(timeout = 30_000)
    fun `a picture in text runs nothing and fetches nothing`() {
        val page = SvgPage.page("<svg onload=\"alert(1)\"><script>alert(2)</script></svg>")
        assertFalse("alert" in page)
        assertTrue("data:image/svg+xml;base64," in page)
        assertEquals(Preview.SVG, Preview.of("a/B.SVG"))
        assertNull(Preview.of("a.txt"))
    }
}
