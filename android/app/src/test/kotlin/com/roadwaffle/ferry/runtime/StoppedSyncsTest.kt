package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncTrigger
import java.io.File

/** Turn Off beside Stop, for a sync that would start again by itself (SPEC §5.7). */
class StoppedSyncsTest : CoreFixture() {
    private fun started(
        sync: Long,
        by: RunTrigger,
    ) = Event.SyncRunStarted(1, sync, by)

    private fun ended(
        sync: Long,
        how: RunResult,
    ) = Event.SyncRunFinished(1, sync, how, RunCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u))

    private suspend fun sync(): Long {
        File(storage.root, "Photos").mkdirs()
        return newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
    }

    private suspend fun triggers(
        id: Long,
        vararg triggers: SyncTrigger,
    ) = core.updateSync(
        id,
        core
            .sync(id)
            .sync.settings
            .copy(triggers = triggers.toList()),
    )

    @Test
    fun `it is offered for a sync that runs when files change, and only once it was stopped`() =
        runBlocking {
            val id = sync()
            val stopped = StoppedSyncs(core)
            triggers(id, SyncTrigger.OnChange(5u))
            assertFalse(stopped.mayStartAgain(core.sync(id)))
            stopped.stopped(id)
            assertTrue(stopped.mayStartAgain(core.sync(id)))
            triggers(id, SyncTrigger.OnOpen)
            assertFalse(stopped.mayStartAgain(core.sync(id)))
        }

    @Test
    fun `it stays while the sync goes on by itself, and goes when it is through or was wanted`() {
        val stopped = StoppedSyncs(core)
        stopped.stopped(1)
        stopped.stopped(2)
        stopped.hear(ended(1, RunResult.FAILED))
        stopped.hear(started(1, RunTrigger.ON_CHANGE))
        stopped.hear(ended(1, RunResult.WAITING))
        assertEquals(setOf(1L, 2L), stopped.ids.value)
        stopped.hear(ended(1, RunResult.DONE))
        stopped.hear(started(2, RunTrigger.MANUAL))
        assertEquals(emptySet<Long>(), stopped.ids.value)
    }

    @Test
    fun `turned off, it holds, and nothing is offered any more`() =
        runBlocking {
            val id = sync()
            triggers(id, SyncTrigger.OnChange(5u))
            val stopped = StoppedSyncs(core)
            stopped.stopped(id)
            stopped.turnOff(id)
            assertFalse(
                core
                    .sync(id)
                    .sync.settings.enabled,
            )
            assertFalse(stopped.mayStartAgain(core.sync(id)))
            assertTrue(id !in stopped.ids.value)
        }
}
