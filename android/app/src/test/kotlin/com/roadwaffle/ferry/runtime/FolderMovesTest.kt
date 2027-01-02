package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.problem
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
    private val moves by lazy { FolderMoves(core, places, syncs, storage, folders, scope) }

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

    private suspend fun isOn(sync: Long) =
        core
            .sync(sync)
            .sync.settings.enabled

    @Test
    fun `a folder that is gone is not switched, at the start, in the middle and after a restart`() =
        runBlocking {
            for (at in listOf("start", "middle", "restart")) {
                val (sync, target) = hiddenSync()
                val before = location(target).path
                val hidden = File(before)
                when (at) {
                    "start" -> {
                        hidden.deleteRecursively()
                        moves.move(location(target), FolderWay.SHOW)
                    }

                    "middle" -> {
                        var count = 0
                        moves.onFile = { if (++count == 2) hidden.deleteRecursively() }
                        moves.move(location(target), FolderWay.SHOW)
                    }

                    else -> {
                        writeDown(target, sync, File(storage.root, "Ferry/Restarted"))
                        hidden.deleteRecursively()
                        moves.resume()
                    }
                }
                assertEquals(at, "app.folder-move.gone", arrived().problem?.code)
                assertEquals(at, before, location(target).path)
                assertTrue(at, isOn(sync))
                assertEquals(at, "", core.settingText("app.folder-move"))
                assertNull(at, syncs.state.value.moving)
                assertEquals("$at: the other folder has everything", letters, File(storage.root, "Letters").tree())
                moves.onFile = {}
                moves.seen()
                core.removeSync(sync, emptyTrash = false)
                File(storage.root, "Ferry").deleteRecursively()
            }
        }

    @Test
    fun `a file written while it moves is the one that the sync takes`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val hidden = File(location(target).path)
            var first: File? = null
            moves.onFile = { file ->
                if (first == null) {
                    first = file
                } else if (file != first && file.path.startsWith(hidden.path)) {
                    // Once, after its copy was made.
                    if (first!!.exists() && first!!.readText() != "newer") first!!.writeText("newer")
                }
            }
            moves.move(location(target), FolderWay.SHOW)
            assertNull(arrived().problem)
            val path = first!!.relativeTo(hidden).path
            assertEquals(letters + (path to "newer"), File(location(target).path).tree())
            syncs.hold(null)
            assertTrue(isOn(sync))
        }

    @Test
    fun `two names that are one in the phone's storage are said, and nothing is made`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val hidden = File(location(target).path)
            File(hidden, "A.TXT").writeText("one")
            moves.move(location(target), FolderWay.SHOW)
            val problem = arrived().problem!!
            assertEquals("app.folder-move.names", problem.code)
            assertEquals(setOf("a.txt", "A.TXT"), problem.names.toSet())
            assertEquals(hidden.path, location(target).path)
            assertEquals(letters + ("A.TXT" to "one"), hidden.tree())
            assertEquals(emptyMap<String, String>(), File(storage.root, "Ferry").tree())
            assertTrue(isOn(sync))
        }

    @Test
    fun `its syncs cannot be started or turned on while it moves`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val settings = core.sync(sync).sync.settings
            val seen = mutableListOf<Any?>()
            moves.onFile = {
                if (seen.isEmpty()) {
                    runBlocking {
                        val now = syncs.state.value
                        val overview = core.sync(sync)
                        seen += now.status(overview)
                        seen += SyncStart.of(overview, now, places.state.value)
                        seen += runCatching { syncs.turn(sync, true) }.exceptionOrNull()?.problem()?.headline
                        // A screen that was open since before has it on.
                        syncs.edit(sync, settings)
                        seen += isOn(sync)
                        syncs.run(sync)
                        seen +=
                            withTimeout(
                                1.minutes,
                            ) { syncs.state.first { sync in it.refused } }.refused[sync]?.problem()?.headline
                    }
                }
            }
            moves.move(location(target), FolderWay.SHOW)
            assertNull(arrived().problem)
            assertEquals(
                listOf(
                    SyncStatus.Moving(false),
                    SyncStart.Moving(false),
                    R.string.moving_refused,
                    false,
                    R.string.moving_refused,
                ),
                seen,
            )
            assertTrue(isOn(sync))
            withTimeout(1.minutes) { syncs.state.first { it.moving == null } }
            settles(sync)
        }

    @Test
    fun `when the old place cannot be emptied it says so, and Try Again ends it`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val hidden = File(location(target).path)
            val deep = File(hidden, "deep")
            assertTrue(deep.setWritable(false))
            try {
                moves.move(location(target), FolderWay.SHOW)
                val problem = arrived().problem!!
                assertTrue(problem.retryable)
                assertEquals(R.string.move_unfinished, problem.advice)
                withTimeout(1.minutes) { moves.state.first { it.unfinished == target } }
                assertFalse(isOn(sync))
                assertEquals(SyncStatus.Moving(true), syncs.state.value.status(core.sync(sync)))
                assertEquals(letters, File(location(target).path).tree())
                // Nothing else is moved before this one is over.
                moves.move(location(target), FolderWay.HIDE)
                assertEquals(target, moves.state.value.unfinished)
            } finally {
                deep.setWritable(true)
            }
            moves.seen()
            moves.again()
            assertNull(arrived().problem)
            assertNull(moves.state.value.unfinished)
            assertFalse(hidden.exists())
            assertEquals(letters, File(location(target).path).tree())
            assertTrue(isOn(sync))
        }

    @Test
    fun `without the phone's storage an unfinished move waits, and nothing is taken for gone`() =
        runBlocking {
            val (sync, target) = hiddenSync()
            val before = location(target).path
            writeDown(target, sync, File(storage.root, "Ferry/Letters"))
            storage.allowed = false
            moves.resume()
            assertEquals(target, moves.state.value.unfinished)
            assertEquals(before, location(target).path)
            assertEquals(letters, File(before).tree())
            storage.allowed = true
            moves.resume()
            assertNull(arrived().problem)
            assertEquals(letters, File(location(target).path).tree())
        }
}
