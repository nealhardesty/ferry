package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** What the one button of a sync does, and what Ctrl R starts in a folder. */
class SyncStartTest : CoreFixture() {
    @Test
    fun `a folder starts each of its syncs that is on, and one that is off is turned on by its own button`() =
        runBlocking {
            val phone = places.phone().id
            listOf("First/Inner", "Second", "Third", "Fourth").forEach { File(storage.root, it).mkdirs() }
            val one = newSync(SyncFolder.Existing(phone, "First"), SyncFolder.Existing(phone, "Second"))
            val two = newSync(SyncFolder.Existing(phone, "First"), SyncFolder.Existing(phone, "Third"))
            val off = newSync(SyncFolder.Existing(phone, "First"), SyncFolder.Existing(phone, "Fourth"))
            for (id in listOf(one, two)) {
                syncs.run(id)
                waitForStatus(id, SyncStatus.UpToDate)
            }
            core.setSyncEnabled(off, false)
            places.reload()
            val now =
                withTimeout(30.seconds) {
                    syncs.state.first {
                        it
                            .sync(off)
                            ?.sync
                            ?.settings
                            ?.enabled == false && it.live.isEmpty()
                    }
                }
            val started = now.startsIn(places.state.value, phone, "First/Inner")
            assertEquals(
                listOf(one to SyncStart.Run, two to SyncStart.Run),
                started.map { it.first.sync.id to it.second },
            )
            assertEquals(SyncStart.TurnOn, SyncStart.of(now.sync(off)!!, now, places.state.value))
            assertEquals(emptyList<Any>(), now.startsIn(places.state.value, phone, "Elsewhere"))
        }
}
