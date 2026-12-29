package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.NewSyncModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConflictChoice
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Which sync a folder belongs to, leaving one out of it, and what waits for an answer afterwards. */
class CarriedTest : CoreFixture() {
    private suspend fun photos(): Long {
        File(storage.root, "Photos/Raw").mkdirs()
        File(storage.root, "Photos/a.txt").writeText("a")
        File(storage.root, "Photos/Raw/big.txt").writeText("big")
        val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
        syncs.run(id)
        waitForStatus(id, SyncStatus.UpToDate)
        places.reload()
        return id
    }

    @Test
    fun `a folder is known to its sync from the phone's own location, on either side`() =
        runBlocking {
            val id = photos()
            val phone = places.phone().id

            fun at(path: String) = syncs.state.value.carrying(places.state.value, phone, path)
            assertEquals(id to "Raw", at("Photos/Raw").single().let { it.sync.sync.id to it.path })
            assertEquals(null, at("Photos").single().pairId)
            val copy = at("Ferry/Photos/Raw").single()
            assertEquals("Raw", copy.path)
            assertTrue(copy.pairId != null)
            assertTrue(at("Pictures").isEmpty())
            assertTrue("a name that only begins the same", at("Photos2").isEmpty())
        }

    @Test
    fun `a folder that is not synced any more keeps its copies, and can be synced again`() =
        runBlocking {
            val id = photos()
            core.skipFolder(id, null, "Raw")
            assertTrue(File(storage.root, "Photos/Raw/.syncignore").exists())
            File(storage.root, "Photos/Raw/new.txt").writeText("new")
            core.startSync(id, uniffi.ferry_ffi.RunTrigger.MANUAL).wait()
            val copy = File(storage.root, "Ferry/Photos/Raw")
            assertTrue(File(copy, "big.txt").exists())
            assertFalse(File(copy, "new.txt").exists())
            assertEquals(listOf("Raw"), core.skippedFolders(id).map { it.path }.distinct())

            core.unskipFolder(id, null, "Raw")
            core.startSync(id, uniffi.ferry_ffi.RunTrigger.MANUAL).wait()
            assertTrue(File(copy, "new.txt").exists())
        }

    @Test
    fun `a new sync leaves out what was switched off before it first ran`() =
        runBlocking {
            File(storage.root, "Photos/Raw").mkdirs()
            File(storage.root, "Photos/a.txt").writeText("a")
            File(storage.root, "Photos/Raw/big.txt").writeText("big")
            val model =
                NewSyncModel(core, places, SyncFolder.Existing(places.phone().id, "Photos")) { one, _ -> one }
            model.setOther(SyncFolder.New(hidden = false))
            model.setSkipped("Raw", true)
            val made = CompletableDeferred<Long>()
            model.start(made::complete)
            val id = withTimeout(30.seconds) { made.await() }
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)
            assertTrue(File(storage.root, "Ferry/Photos/a.txt").exists())
            assertFalse(File(storage.root, "Ferry/Photos/Raw/big.txt").exists())
            assertTrue(File(storage.root, "Photos/Raw/big.txt").exists())
        }

    @Test
    fun `what a run removed comes back from the trash, and a conflict ends as it was answered`() =
        runBlocking {
            val id = photos()
            repeat(20) { File(storage.root, "Photos/more$it.txt").writeText("$it") }
            core.startSync(id, uniffi.ferry_ffi.RunTrigger.MANUAL).wait()
            File(storage.root, "Photos/a.txt").delete()
            core.startSync(id, uniffi.ferry_ffi.RunTrigger.MANUAL).wait()
            val copy = File(storage.root, "Ferry/Photos/a.txt")
            assertFalse(copy.exists())
            val pair =
                core
                    .sync(id)
                    .targets
                    .single()
                    .pairId
            val entry = core.syncTrash(pair, null, 10u).entries.single()
            core.restoreTrash(pair, entry.id)
            assertEquals("a", copy.readText())
            assertEquals(0uL, core.syncTrashSummary(id).entries)

            // An emptied file against one with content is what Ferry never decides by itself (SPEC §6.7).
            File(storage.root, "Photos/more1.txt").writeText("")
            core.startSync(id, uniffi.ferry_ffi.RunTrigger.MANUAL).wait()
            val conflicts = core.conflicts(id, true, null, 10u).conflicts
            if (conflicts.isEmpty()) error("no conflict: ${core.syncRuns(id, null, 1u).runs}")
            val conflict = conflicts.single()
            assertTrue(core.resolveConflict(conflict.id, ConflictChoice.KEEP_TARGET))
            assertEquals("1", File(storage.root, "Photos/more1.txt").readText())
        }
}
