package com.roadwaffle.ferry.ui.syncs

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.reasons
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.SyncAction
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** The preview of a sync, over the real core. */
class ReviewModelTest : CoreFixture() {
    private suspend fun made(files: Int): Long {
        val phone = places.phone().id
        val first = File(storage.root, "First").apply { mkdirs() }
        File(storage.root, "Second").mkdirs()
        repeat(files) { File(first, "%03d.txt".format(it)).writeText("$it") }
        return newSync(SyncFolder.Existing(phone, "First"), SyncFolder.Existing(phone, "Second"))
    }

    private suspend fun ReviewModel.until(ready: (ReviewState) -> Boolean) =
        withTimeout(30.seconds) { state.first { !it.loading && ready(it) } }

    private fun second() = File(storage.root, "Second").listFiles()!!.count { it.extension == "txt" }

    @Test
    fun `it lists a hundred at a time, each with its reason, and runs in place`() =
        runBlocking {
            val sync = made(130)
            val model = ReviewModel(core, sync, events)
            model.load()
            val shown = model.until { it.items.isNotEmpty() }
            assertEquals(100, shown.items.size)
            assertTrue(shown.items.all { it.reasonCode in reasons })
            assertTrue(shown.firstRun)
            model.more()
            assertEquals(130, model.until { it.items.size > 100 }.items.size)
            assertEquals("nothing is done yet", 0, second())
            model.go(syncs) {}
            val ending = model.until { it.ending != null }.ending
            assertTrue(ending.toString(), ending is ReviewEnding.Ran)
            assertEquals(130, second())
        }

    @Test
    fun `a kind of change can be shown alone, however far down it is`() =
        runBlocking {
            val sync = made(130)
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            File(storage.root, "First/129.txt").delete()
            repeat(120) { File(storage.root, "First/%03d.txt".format(it)).writeText("changed $it") }
            val model = ReviewModel(core, sync, events)
            model.load()
            model.until { it.items.isNotEmpty() }
            model.only(SyncAction.TRASH)
            val found = model.until { now -> !now.listing && now.action != null && now.items.isNotEmpty() }
            assertEquals(listOf("129.txt"), found.items.map { it.path })
        }

    @Test
    fun `a folder that is gone is a fault and not a wait`() =
        runBlocking {
            val sync = made(1)
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            File(storage.root, "Second").deleteRecursively()
            val model = ReviewModel(core, sync, events)
            model.load()
            val pair = model.until { !it.pairs.isNullOrEmpty() }.pairs!!.single()
            assertEquals("not_found", pair.failure()?.code)
            assertNull(pair.copy(waiting = "locked:target").failure())
            assertNull(pair.copy(waiting = "offline").failure())
        }

    @Test
    fun `what was not shown is not run unseen`() =
        runBlocking {
            val sync = made(40)
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            File(storage.root, "First/new.txt").writeText("new")
            val model = ReviewModel(core, sync, events)
            model.load()
            model.until { it.items.isNotEmpty() }
            // After it was shown nearly everything goes: the guard stops that, since nobody has seen it.
            File(storage.root, "First")
                .listFiles()!!
                .filter { it.name != "new.txt" }
                .drop(2)
                .forEach { it.delete() }
            model.go(syncs) {}
            assertEquals(ReviewEnding.Moved, model.until { it.ending != null }.ending)
            assertEquals(40, second())
            assertFalse(File(storage.root, "Second/new.txt").exists())
        }
}
