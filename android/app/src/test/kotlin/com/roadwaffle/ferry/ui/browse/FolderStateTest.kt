package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** What a folder says beside its files: how many, how much room, and whether they are from last time. */
class FolderStateTest : CoreFixture() {
    private suspend fun FolderModel.until(what: (FolderState) -> Boolean): FolderState =
        withTimeout(30.seconds) { state.first(what) }

    @Test
    fun `hidden files are counted, Ferry's own are not, and the room left is said`() =
        runBlocking {
            val one = File(storage.root, "One").apply { mkdirs() }
            listOf("a.txt", "b.txt", ".profile").forEach { File(one, it).writeText(it) }
            val phone = places.phone().id
            val id = newSync(SyncFolder.Existing(phone, "One"), SyncFolder.New(hidden = false))
            core.startSync(id, RunTrigger.MANUAL).wait()
            File(one, "a.txt").delete()
            core.startSync(id, RunTrigger.MANUAL).wait()
            val copy = File(storage.root, "Ferry/One")
            assertTrue(File(copy, ".sync-trash").isDirectory)
            core.setShowHidden(phone, false)
            val shown =
                FolderModel(core, events, phone, "Ferry/One").until {
                    it.loaded && it.items.isNotEmpty() &&
                        it.free != null
                }
            assertEquals(listOf("b.txt"), shown.items.map { it.name })
            assertEquals(1, shown.hidden)
            assertTrue(shown.writable)
            assertFalse(shown.isOld)
        }

    @Test
    fun `what cannot be read again stays, as what was there last time, until it can`() =
        runBlocking {
            val one = File(storage.root, "One").apply { mkdirs() }
            File(one, "a.txt").writeText("a")
            val model = FolderModel(core, events, places.phone().id, "One")
            model.until { it.items.size == 1 && !it.refreshing }
            val away = File(storage.root, "Away")
            assertTrue(one.renameTo(away))
            model.refresh()
            val old = model.until { it.problem != null }
            assertTrue(old.isOld)
            assertEquals(listOf("a.txt"), old.items.map { it.name })
            assertTrue(away.renameTo(one))
            model.refresh()
            val fresh = model.until { it.problem == null && !it.refreshing }
            assertFalse(fresh.isOld)
            assertEquals(1, fresh.items.size)
        }

    @Test
    fun `a folder that was never read has a problem and nothing old`() =
        runBlocking {
            val state = FolderModel(core, events, places.phone().id, "Nowhere").until { it.problem != null }
            assertTrue(state.loaded)
            assertNotNull(state.problem)
            assertFalse(state.isOld)
            assertNull(state.failed)
        }

    @Test
    fun `while syncs run an empty folder says that it is empty, with no sign that Ferry looks again`() =
        runBlocking {
            File(storage.root, "One").mkdirs()
            val phone = places.phone().id
            val model = FolderModel(core, events, phone, "One")
            model.until { it.loaded && !it.refreshing }
            val seen = java.util.concurrent.CopyOnWriteArrayList<Boolean>()
            val watching = launch(Dispatchers.Default) { model.state.collect { seen += it.refreshing } }
            // Ferry looks again only at what it read more than five seconds ago.
            delay(5_200)
            repeat(20) {
                events.emit(Event.SyncRunFinished(1, 1, RunResult.DONE, RunCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u)))
                delay(20)
            }
            watching.cancel()
            assertTrue(
                model.state.value.items
                    .isEmpty(),
            )
            assertFalse(seen.any { it })
        }
}
