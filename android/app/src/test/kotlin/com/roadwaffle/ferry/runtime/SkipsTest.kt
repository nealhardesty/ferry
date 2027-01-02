package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.NotSynced
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Don't Sync This, its questions, and what becomes of the copies. */
class SkipsTest : CoreFixture() {
    private val skips by lazy { Skips(core, places, syncs, scope) }

    private suspend fun until(ready: (SkipState) -> Boolean): SkipState =
        withTimeout(30.seconds) {
            val now = skips.state.first { ready(it) || it.problem != null }
            assertNull(now.problem)
            now
        }

    private val first get() = File(storage.root, "First")

    private suspend fun synced(other: String): Long {
        val phone = places.phone().id
        File(first, "Films").mkdirs()
        File(first, "Films/one.bin").writeBytes(ByteArray(1000))
        File(first, "Films/two.bin").writeBytes(ByteArray(500))
        File(first, "note.txt").writeText("note")
        File(storage.root, other).mkdirs()
        val sync = newSync(SyncFolder.Existing(phone, "First"), SyncFolder.Existing(phone, other))
        syncs.run(sync)
        waitForStatus(sync, SyncStatus.UpToDate)
        return sync
    }

    private suspend fun lists(sync: Long) = NotSynced.of(core.skippedFolders(sync), core.exclusions(sync))

    @Test
    fun `one tap leaves a folder out, its copies stay, and Undo takes it back`() =
        runBlocking {
            val sync = synced("Second")
            val phone = places.phone().id
            skips.start(phone, "First/Films", isFolder = true)
            val notice = until { it.notice != null }.notice as SkipNotice.Left
            assertTrue(notice.canUndo)
            assertTrue(File(first, "Films/.syncignore").exists())
            assertTrue(File(storage.root, "Second/Films/one.bin").exists())
            assertEquals(listOf("Films"), lists(sync).map { it.path })
            skips.undo(notice.item)
            until { it.notice is SkipNotice.Back }
            assertFalse(File(first, "Films/.syncignore").exists())
            assertEquals(emptyList<NotSynced>(), lists(sync))
        }

    @Test
    fun `removing the copies says how many, keeps what differs, and never touches the first folder`() =
        runBlocking {
            synced("Second")
            val phone = places.phone().id
            skips.start(phone, "First/Films", isFolder = true)
            val left = until { it.notice != null }.notice as SkipNotice.Left
            File(storage.root, "Second/Films/two.bin").writeText("only here")
            skips.ask(left.item, leavesOut = false)
            val asked = until { it.copies?.counting == false }.copies!!
            assertNotNull(asked.files)
            assertTrue(asked.bytes!! >= 1000u)
            skips.removeCopies()
            val outcome = until { it.copies?.outcome != null }.copies!!.outcome!!
            assertTrue("what differs is named", outcome.kept.any { it.contains("two.bin") })
            assertFalse(File(storage.root, "Second/Films/one.bin").exists())
            assertEquals("only here", File(storage.root, "Second/Films/two.bin").readText())
            assertEquals(1000, File(first, "Films/one.bin").length())
            assertEquals(500, File(first, "Films/two.bin").length())
        }

    @Test
    fun `where two syncs have the folder it asks, and one alone can leave it out`() =
        runBlocking {
            val one = synced("Second")
            val two = synced("Third")
            val phone = places.phone().id
            skips.start(phone, "First/Films", isFolder = true)
            val request = until { it.request != null }.request!!
            assertEquals(SkipRequest.Why.SEVERAL_SYNCS, request.why)
            assertEquals(
                setOf(one, two),
                request.item.carried
                    .map { it.sync.sync.id }
                    .toSet(),
            )
            skips.only(request, request.item.carried.first { it.sync.sync.id == two })
            until { it.notice != null }
            assertFalse(File(first, "Films/.syncignore").exists())
            assertEquals(emptyList<NotSynced>(), lists(one))
            assertEquals(1, lists(two).size)
        }

    @Test
    fun `a file is asked about, and its copies can go`() =
        runBlocking {
            val sync = synced("Second")
            val phone = places.phone().id
            skips.start(phone, "First/note.txt", isFolder = false)
            assertTrue(until { it.copies?.counting == false }.copies!!.leavesOut)
            skips.removeCopies()
            assertEquals(1uL, until { it.copies?.outcome != null }.copies!!.outcome!!.removed)
            assertEquals("note", File(first, "note.txt").readText())
            assertFalse(File(storage.root, "Second/note.txt").exists())
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            assertEquals("note", File(first, "note.txt").readText())
        }

    @Test
    fun `inside a folder that is left out it says which one`() =
        runBlocking {
            synced("Second")
            val phone = places.phone().id
            File(first, "Films/Old").mkdirs()
            skips.start(phone, "First/Films", isFolder = true)
            until { it.notice != null }
            skips.again(phone, "First/Films/Old", isFolder = true)
            assertEquals("Films", until { it.still != null }.still?.above)
        }

    @Test
    fun `a file that two syncs have is left out of the one that is chosen, or of both`() =
        runBlocking {
            val one = synced("Second")
            val two = synced("Third")
            skips.start(places.phone().id, "First/note.txt", isFolder = false)
            val all = until { it.copies?.counting == false }.copies!!
            assertEquals(2, all.among.size)
            assertEquals(2, all.item.carried.size)
            skips.choose(all.among.first { it.sync.sync.id == two })
            val asked =
                until {
                    it.copies
                        ?.item
                        ?.carried
                        ?.size == 1 && it.copies?.counting == false
                }.copies!!
            assertEquals("the other is still offered", 2, asked.among.size)
            assertEquals(1uL, asked.files)
            skips.removeCopies()
            until { it.copies?.outcome != null }
            assertFalse(File(storage.root, "Third/note.txt").exists())
            assertEquals("note", File(storage.root, "Second/note.txt").readText())
            assertEquals(emptyList<NotSynced>(), lists(one))
            assertEquals(listOf("note.txt"), lists(two).map { it.path })
        }
}
