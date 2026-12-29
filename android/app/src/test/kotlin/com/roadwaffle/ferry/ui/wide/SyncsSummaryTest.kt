package com.roadwaffle.ferry.ui.wide

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.Event
import java.io.File
import kotlin.time.Duration.Companion.seconds

class SyncsSummaryTest : CoreFixture() {
    @Test
    fun `it counts what gets no further by itself`() {
        val statuses =
            listOf(
                SyncStatus.NeedsApproval,
                SyncStatus.Failed(null),
                SyncStatus.Overdue(null),
                SyncStatus.Problems,
                SyncStatus.Waiting("offline"),
                SyncStatus.Syncing,
                SyncStatus.Off,
            )
        assertEquals(SyncsSummary(4, 1, 7, 2), SyncsSummary.of(statuses, 2))
    }

    @Test
    fun `several runs together never claim more than is known`() {
        val state = { a: Float?, b: Float? ->
            SyncsState(live = mapOf(1L to LiveRun(1, fraction = a), 2L to LiveRun(2, fraction = b)))
        }
        assertNull(together(state(0.5f, null)).fraction)
        assertEquals(0.5f, together(state(0.25f, 0.75f)).fraction)
    }

    @Test
    fun `how a run ended is said with what it did`() =
        runBlocking {
            File(storage.root, "One").apply { mkdirs() }.resolve("a.txt").writeText("a")
            val phone = places.phone()
            val id = newSync(SyncFolder.Existing(phone.id, "One"), SyncFolder.New(hidden = true))

            suspend fun end(): Ending? {
                val heard = CompletableDeferred<Event.SyncRunFinished>()
                val ear =
                    scope.launch(start = CoroutineStart.UNDISPATCHED) {
                        heard.complete(events.filterIsInstance<Event.SyncRunFinished>().first())
                    }
                syncs.run(id)
                val event = withTimeout(30.seconds) { heard.await() }
                ear.cancel()
                val run = core.syncs().first { it.sync.id == id }.lastRun
                return Ending.of(id, "One", event.result, event.counts, run)
            }
            assertEquals(Ending(id, "One", Ending.Kind.SYNCED, 1), end())
            assertEquals(Ending(id, "One", Ending.Kind.NOTHING), end())
            // Problems stay on the strip until they are seen, and not longer than there are any.
            syncs.reload()
            assertFalse(Ending(id, "One", Ending.Kind.PROBLEMS).holds(syncs.state.value))
            assertFalse(Ending(id + 1, "Gone", Ending.Kind.PROBLEMS).holds(syncs.state.value))
            assertTrue(Ending(id, "One", Ending.Kind.NOTHING).holds(syncs.state.value))
        }
}
