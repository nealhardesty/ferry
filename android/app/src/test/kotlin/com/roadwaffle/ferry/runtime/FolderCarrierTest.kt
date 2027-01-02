package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** What a move makes of a folder that others write to while it is on its way, and of one that is cut off. */
class FolderCarrierTest {
    @get:Rule val temporary = TemporaryFolder()

    private val from by lazy { File(temporary.root, "old/Letters") }
    private val to by lazy { File(temporary.root, "new/Letters") }
    private val kept by lazy { File(temporary.root, "kept.txt") }
    private val letters = mapOf("a.txt" to "one", "deep/b.txt" to "two", "deep/er/c.txt" to "three")
    private var clock = 1_700_000_000_000

    @Before
    fun fill() = letters.forEach { (path, text) -> File(from, path).put(text) }

    /** Each written a second after the one before. */
    private fun File.put(text: String) {
        parentFile!!.mkdirs()
        writeText(text)
        clock += 1000
        setLastModified(clock)
    }

    private fun File.tree(): Map<String, String> =
        walk().filter { it.isFile }.associate { it.relativeTo(this).path to it.readText() }

    /** As a new process does it: only what was written down is known. */
    private fun <T> carrier(
        onFile: (File) -> Unit = {},
        work: FolderCarrier.() -> T,
    ): T =
        MoveLedger(kept).use { ledger ->
            FolderCarrier(from, to, "test", ledger, isParticular = true).also { it.onFile = onFile }.work()
        }

    /** Once, when the second file comes up: what was done to the first. */
    private fun afterFirst(change: (File) -> Unit): (File) -> Unit {
        val seen = mutableListOf<File>()
        return { file ->
            if (seen.size == 1 && file != seen.first()) change(seen.first())
            seen += file
        }
    }

    @Test
    fun `a file that changes after its copy is brought again under its own name`() {
        var changed = ""
        carrier(
            afterFirst {
                changed = it.relativeTo(from).path
                it.put("newer")
            },
        ) { copy() }
        assertEquals(letters + (changed to "newer"), to.tree())
    }

    @Test
    fun `a file that is taken out meanwhile does not come back, nor its folder`() {
        carrier { copy() }
        File(from, "deep").deleteRecursively()
        carrier { copy() }
        assertEquals(mapOf("a.txt" to "one"), to.tree())
        assertFalse(File(to, "deep").exists())
    }

    @Test
    fun `a copy that somebody wrote to is never replaced nor removed`() {
        carrier { copy() }
        File(to, "a.txt").put("theirs")
        File(from, "a.txt").put("newest")
        File(to, "deep/b.txt").put("theirs too")
        File(from, "deep/b.txt").delete()
        carrier { copy() }
        assertEquals(
            mapOf("a.txt" to "newest", "a 2.txt" to "theirs", "deep/b.txt" to "theirs too", "deep/er/c.txt" to "three"),
            to.tree(),
        )
    }

    @Test
    fun `the older one goes beside when the copy is the newer`() {
        carrier { copy() }
        File(from, "a.txt").put("mine")
        File(to, "a.txt").put("theirs, later")
        carrier { settle() }
        assertEquals(letters + mapOf("a.txt" to "theirs, later", "a 2.txt" to "mine"), to.tree())
        assertFalse(from.exists())
    }

    @Test
    fun `after the switch a change in the old place takes its name, and a lost copy is brought again`() {
        carrier { copy() }
        File(from, "a.txt").put("newer")
        File(from, "new/late.txt").put("late")
        File(to, "deep").deleteRecursively()
        carrier { settle() }
        assertEquals(letters + mapOf("a.txt" to "newer", "new/late.txt" to "late"), to.tree())
        assertFalse(from.exists())
    }

    @Test
    fun `a name beside is not one that another file has`() {
        File(from, "a 2.txt").put("second")
        File(to, "a.txt").put("theirs")
        carrier {
            copy()
            settle()
        }
        assertEquals(letters + mapOf("a.txt" to "theirs", "a 2.txt" to "second", "a 3.txt" to "one"), to.tree())
    }

    @Test
    fun `a folder that is gone ends it, before, in the middle and at the end`() {
        assertThrows(MoveRefusal.Gone::class.java) { carrier(afterFirst { from.deleteRecursively() }) { copy() } }
        assertTrue("what was copied is all there is", carrier { undo() })
        assertEquals(1, to.tree().size)
        assertThrows(MoveRefusal.Gone::class.java) { carrier { copy() } }
        assertEquals(1, to.tree().size)
        assertThrows(MoveRefusal.Gone::class.java) { carrier { check() } }
    }

    @Test
    fun `taken back, only what it brought goes`() {
        File(to, "own.txt").put("own")
        carrier { copy() }
        File(to, "deep/b.txt").put("theirs")
        // Gone from the old place since: the copy is the last there is.
        File(from, "a.txt").delete()
        assertTrue(carrier { undo() })
        assertEquals(mapOf("own.txt" to "own", "deep/b.txt" to "theirs", "a.txt" to "one"), to.tree())
        assertEquals(letters - "a.txt", from.tree())
    }

    @Test
    fun `files that never rest end it, and nothing is lost`() {
        var count = 0
        assertThrows(MoveRefusal.Busy::class.java) {
            carrier({ File(from, "log.txt").put("line ${count++}") }) { copy() }
        }
        assertFalse(carrier { undo() })
        assertEquals(letters, from.tree() - "log.txt")
    }

    @Test
    fun `two names that are one, and no copy is made`() {
        File(from, "deep/B.TXT").put("another")
        val clash = assertThrows(MoveRefusal.Clash::class.java) { carrier { copy() } }
        assertEquals(setOf("b.txt", "B.TXT"), setOf(clash.one, clash.two))
        assertFalse(to.exists())
        File(from, "deep/B.TXT").delete()
        File(from, "Deep/x.txt").put("a folder")
        assertThrows(MoveRefusal.Clash::class.java) { carrier { copy() } }
        assertFalse(to.exists())
    }

    @Test
    fun `cut off at any file, in any phase, it ends with everything once`() {
        class Cut : RuntimeException()
        for (phase in 0..1) {
            for (at in 1..letters.size) {
                to.deleteRecursively()
                from.deleteRecursively()
                kept.delete()
                fill()
                if (phase == 1) carrier { copy() }
                var count = 0
                val cut: (File) -> Unit = { if (++count == at) throw Cut() }
                assertThrows(Cut::class.java) { carrier(cut) { if (phase == 0) copy() else settle() } }
                // A line that was cut short says nothing.
                kept.appendText("{\"path\":\"a.t")
                if (phase == 0) carrier { copy() }
                carrier { settle() }
                assertEquals("phase $phase, file $at", letters, to.tree())
                assertFalse(from.exists())
            }
        }
    }
}
