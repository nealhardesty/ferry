package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.ui.syncs.covered
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.RunTrigger
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** What one tap on a folder offers, does, and takes back (SPEC §16.2). */
class QuickSyncTest : CoreFixture() {
    private val asked = CompletableDeferred<Long>()
    private val quick by lazy { QuickSyncs(core, places, syncs, scope, null) { asked.complete(it) } }

    private suspend fun phone() = places.phone().id

    /** Another place to sync to: a folder that stands for a disk of its own. */
    private suspend fun disk(): Long {
        val folder = temporary.newFolder("disk").canonicalFile
        val made =
            core.addLocation(
                LocationDraft("Disk", null, folder.path, null, createFolder = false, probe = true),
            )
        places.reload()
        return made.id
    }

    private suspend fun offer(
        path: String,
        at: Long? = null,
    ): QuickOffer {
        syncs.reload()
        places.reload()
        return quick.offer(syncs.state.value, places.state.value, quick.state.value, at ?: phone(), path)
    }

    private fun folder(
        name: String,
        vararg files: Pair<String, String>,
    ) = File(storage.root, name).also { folder ->
        folder.mkdirs()
        files.forEach { (file, text) -> File(folder, file).writeText(text) }
    }

    private suspend fun made(): QuickNotice.Made =
        withTimeout(30.seconds) {
            quick.state
                .first { it.notice is QuickNotice.Made || it.problem != null }
                .also { assertNull(it.problem) }
                .notice as QuickNotice.Made
        }

    @Test
    fun `with nowhere to go yet New Sync asks, and afterwards one tap is enough`() =
        runBlocking {
            folder("Photos", "a.txt" to "a")
            assertEquals(QuickOffer.Choose, offer("Photos"))
            quick.choose(QuickPlace(disk(), "Backups"))
            val to = offer("Photos") as QuickOffer.To
            assertEquals("Backups/Photos" to "Disk › Backups", to.path to to.label)

            quick.make(phone(), "Photos", to)
            val notice = made()
            assertEquals("Photos" to "Disk › Backups › Photos", notice.name to notice.label)
            waitForStatus(notice.syncId, SyncStatus.UpToDate)
            assertEquals("a", File(temporary.root, "disk/Backups/Photos/a.txt").readText())
            assertEquals(to.place, quick.state.value.last)
            assertFalse(asked.isCompleted)

            val now = offer("Photos") as QuickOffer.SyncNow
            assertEquals(notice.syncId to false, now.sync.sync.id to now.partOf)
            assertTrue((offer("Photos/Inside") as QuickOffer.SyncNow).partOf)
        }

    @Test
    fun `taken back, the sync goes and what it copied stays`() =
        runBlocking {
            folder("Photos", "a.txt" to "a")
            quick.choose(QuickPlace(disk()))
            quick.make(phone(), "Photos", offer("Photos") as QuickOffer.To)
            val id = made().syncId
            waitForStatus(id, SyncStatus.UpToDate)
            quick.cancel(id)
            withTimeout(30.seconds) { quick.state.first { it.notice == QuickNotice.Removed } }
            assertTrue(core.syncs().isEmpty())
            assertTrue(File(storage.root, "Photos/a.txt").exists())
            assertTrue(File(temporary.root, "disk/Photos/a.txt").exists())
        }

    @Test
    fun `different files under the same name change nothing, and the question is shown`() =
        runBlocking {
            folder("Photos", "a.txt" to "from the phone")
            val disk = disk()
            File(temporary.root, "disk/Photos").mkdirs()
            File(temporary.root, "disk/Photos/a.txt").writeText("another one altogether")
            quick.choose(QuickPlace(disk))
            quick.make(phone(), "Photos", offer("Photos") as QuickOffer.To)
            val id = made().syncId
            assertEquals(id, withTimeout(30.seconds) { asked.await() })
            assertNull("the question takes the notice's place", quick.state.value.notice)
            assertEquals("from the phone", File(storage.root, "Photos/a.txt").readText())
            assertEquals("another one altogether", File(temporary.root, "disk/Photos/a.txt").readText())
        }

    @Test
    fun `what would overlap is not done with one tap`() =
        runBlocking {
            folder("Photos/Raw", "a.txt" to "a")
            folder("Ferry/Music")
            newSync(SyncFolder.Existing(phone(), "Photos/Raw"), SyncFolder.New(hidden = false))
            assertEquals("Raw", (offer("Photos") as QuickOffer.HoldsASync).name)
            assertEquals(QuickOffer.FerrysOwn, offer("Photos/Raw/.sync-trash/2026"))
            quick.choose(QuickPlace(phone(), "Ferry"))
            assertEquals("onto itself", QuickOffer.Choose, offer("Ferry/Music"))
            quick.choose(QuickPlace(phone(), "Elsewhere/In"))
            assertEquals("into itself", QuickOffer.Choose, offer("Elsewhere"))
            quick.choose(QuickPlace(phone(), "Ferry"))
            assertEquals("all of the phone has a sync in it", "Raw", (offer("") as QuickOffer.HoldsASync).name)
            assertTrue("a neighbour is fine", offer("Elsewhere") is QuickOffer.To)
            assertEquals("over the side of another sync", QuickOffer.Choose, offer("Elsewhere/Raw"))
            quick.choose(QuickPlace(9_999))
            assertEquals("a place that is gone", QuickOffer.Choose, offer("Elsewhere"))
        }

    @Test
    fun `a folder on a server comes down to Ferry's own, and a vault asks`() =
        runBlocking {
            val disk = disk()
            syncs.reload()

            fun placesWith(kind: LocationKind) =
                places.state.value.copy(
                    all =
                        places.state.value.all
                            .map { if (it.id == disk) it.copy(kind = kind) else it },
                )

            fun offered(kind: LocationKind) =
                placesWith(kind).let { quick.offer(syncs.state.value, it, quick.state.value, disk, "Films/Old") }
            phone()
            places.reload()
            val to = offered(LocationKind.REMOTE) as QuickOffer.To
            assertEquals("Ferry/Old" to "This Phone › Ferry", to.path to to.label)
            assertEquals(QuickOffer.Choose, offered(LocationKind.VAULT))
        }

    @Test
    fun `the next goes beside the last one made, and never to a private folder`() =
        runBlocking {
            folder("Photos", "a.txt" to "a")
            folder("Notes", "b.txt" to "b")
            quick.made(newSync(SyncFolder.Existing(phone(), "Photos"), SyncFolder.New(hidden = false)))
            val last = withTimeout(30.seconds) { quick.state.first { it.last != null } }.last
            assertEquals(QuickPlace(phone(), "Ferry"), last)
            val hidden = newSync(SyncFolder.Existing(phone(), "Notes"), SyncFolder.New(hidden = true))
            places.reload()
            val other =
                core
                    .syncs()
                    .single { it.sync.id == hidden }
                    .targets
                    .single()
                    .locationId
            assertNull(QuickSync.after(places.state.value, other, places::isHiddenFromOthers))
            assertEquals(last, QuickPlace.of(last?.text))
            assertNull(QuickPlace.of("nonsense"))
        }

    @Test
    fun `only what was on screen is agreed to`() =
        runBlocking {
            folder("Photos", "a.txt" to "one")
            folder("Copy", "a.txt" to "the other one")
            val id = newSync(SyncFolder.Existing(phone(), "Photos"), SyncFolder.Existing(phone(), "Copy"))
            val shown = core.previewSync(id).pairs()
            val stopped = core.startSync(id, RunTrigger.MANUAL).wait()
            assertTrue(stopped.needsApproval)
            assertTrue(covered(stopped.pairs, shown))
            assertFalse(covered(stopped.pairs, shown.map { it.copy(guards = emptyList()) }))
            assertFalse(covered(stopped.pairs, emptyList()))
        }
}
