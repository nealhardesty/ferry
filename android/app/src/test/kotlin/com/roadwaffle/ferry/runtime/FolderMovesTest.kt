package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.time.Duration.Companion.minutes

/** A sync's folder that goes between the two places on a phone, whole and cut off at every point. */
class FolderMovesTest : CoreFixture() {
    private val moves by lazy { FolderMoves(core, places, storage, folders, scope) }

    private fun File.tree(): Map<String, String> =
        walk().filter { it.isFile }.associate { it.relativeTo(this).path to it.readText() }

    private val letters = mapOf("a.txt" to "one", "deep/b.txt" to "two", "deep/er/c.txt" to "three")

    /** A sync between a folder of the phone and one only Ferry sees, which has run. */
    private suspend fun hiddenSync(): Pair<Long, Long> {
        val phone = places.phone().id
        val from = File(storage.root, "Letters")
        letters.forEach { (path, text) -> File(from, path).apply { parentFile!!.mkdirs() }.writeText(text) }
        val sync = newSync(SyncFolder.Existing(phone, "Letters"), SyncFolder.New(hidden = true))
        syncs.run(sync)
        waitForStatus(sync, SyncStatus.UpToDate)
        places.reload()
        return sync to
            core
                .sync(sync)
                .targets
                .single()
                .locationId
    }

    private suspend fun arrived() =
        withTimeout(1.minutes) { moves.state.first { it.arrived != null || it.problem != null } }

    private suspend fun location(id: Long) = core.locations().first { it.id == id }

    /** The run after a move shows its plan; approved, it finds everything the same. */
    private suspend fun settles(sync: Long) {
        waitForStatus(sync, SyncStatus.NeedsApproval)
        val pending = core.pendingApproval(sync)!!
        syncs.approve(sync, pending.id)
        waitForStatus(sync, SyncStatus.UpToDate)
        val last = core.sync(sync).lastRun!!
        assertEquals(
            "nothing is copied or removed",
            0uL,
            last.counts.run {
                filesToHub + filesToTarget + trashed +
                    conflicts
            },
        )
    }

    @Test
    fun `a hidden folder is shown with everything in it, and hidden again`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val hidden = File(location(target).path)
            assertEquals(FolderWay.SHOW, moves.way(location(target), places.state.value))
            moves.move(location(target), FolderWay.SHOW)
            assertNull(arrived().problem)
            val shown = File(location(target).path)
            assertEquals(File(storage.root, "Ferry"), shown.parentFile)
            assertEquals(letters, shown.tree())
            assertFalse("nothing is left behind", hidden.exists())
            assertFalse(location(target).name.contains("Hidden"))
            assertTrue(
                core
                    .sync(sync)
                    .sync.settings.enabled,
            )
            settles(sync)

            places.reload()
            assertEquals(FolderWay.HIDE, moves.way(location(target), places.state.value))
            moves.seen()
            moves.move(location(target), FolderWay.HIDE)
            assertNull(arrived().problem)
            assertEquals(letters, File(location(target).path).tree())
            assertTrue(places.isHiddenFromOthers(location(target)))
            assertFalse(shown.exists())
        }

    @Test
    fun `a folder inside another place is not moved`() =
        runBlocking {
            val phone = places.phone().id
            File(storage.root, "Ferry/Photos").mkdirs()
            val inside = core.addSyncFolder(phone, "Ferry/Photos", createFolder = false)
            places.reload()
            assertNull(moves.way(inside, places.state.value))
            assertNull(moves.way(location(phone), places.state.value))
        }

    /** Writes down what a start writes, as if the process had ended right after. */
    private suspend fun writeDown(
        location: Long,
        sync: Long,
        to: File,
    ) {
        val from = core.locations().first { it.id == location }.path
        val move = FolderMove("cutoff01", location, FolderWay.SHOW, from, to.path, listOf(sync))
        core.setSettingText("app.folder-move", Json.encodeToString(move))
        core.setSyncEnabled(sync, false)
    }

    @Test
    fun `cut off while it copies, the next start goes on and nothing is half there`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val to = File(storage.root, "Ferry/Letters")
            val hidden = File(location(target).path)
            writeDown(target, sync, to)
            to.mkdirs()
            File(to, "a.txt").writeText("one")
            File(to, ".b.txt.~tmp-cutoff01").writeText("tw")
            moves.resume()
            assertEquals(letters, to.tree())
            assertEquals(to.path, location(target).path)
            assertFalse(hidden.exists())
            assertTrue(
                "the sync is on again",
                core
                    .sync(sync)
                    .sync.settings.enabled,
            )
            assertEquals("", core.settingText("app.folder-move"))
        }

    @Test
    fun `cut off while it empties the old place, what changed meanwhile is kept beside the other`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val to = File(storage.root, "Ferry/Letters")
            val hidden = File(location(target).path)
            writeDown(target, sync, to)
            hidden.copyRecursively(to)
            core.updateLocationBookmark(target, null, to.path)
            File(hidden, "a.txt").delete()
            // Written by somebody on each side after the copy was made.
            File(to, "deep/b.txt").writeText("new here")
            File(hidden, "late.txt").writeText("late")
            moves.resume()
            val all = to.tree()
            assertEquals("new here", all["deep/b.txt"])
            assertEquals("two", all["deep/b 2.txt"])
            assertEquals("late", all["late.txt"])
            assertEquals("one", all["a.txt"])
            assertFalse(hidden.exists())
        }

    @Test
    fun `when it cannot be copied, the folder stays where it was and the sync stays on`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val before = location(target).path
            // A file has the name of the folder that everything goes into.
            File(storage.root, "Ferry").writeText("mine")
            moves.move(location(target), FolderWay.SHOW)
            assertEquals("app.folder-move", arrived().problem?.code)
            assertEquals(before, location(target).path)
            assertEquals(letters, File(before).tree())
            assertEquals("mine", File(storage.root, "Ferry").readText())
            assertTrue(
                core
                    .sync(sync)
                    .sync.settings.enabled,
            )
            assertEquals("", core.settingText("app.folder-move"))
        }
}
