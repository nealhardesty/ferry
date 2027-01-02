package com.roadwaffle.ferry.ui.syncs

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.common.numberIn
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConflictRule
import java.io.File
import kotlin.time.Duration.Companion.seconds

class LimitsTest : CoreFixture() {
    @Test
    fun `a limit is any number between its two ends`() {
        assertEquals(17, numberIn(" 17 ", PERCENT))
        assertNull(numberIn("4", PERCENT))
        assertNull(numberIn("101", PERCENT))
        assertNull(numberIn("", DAYS))
        assertNull(numberIn("ten", MEGABYTES))
        assertEquals(listOf(5, 10, 17, 25), listOf(5, 10, 25).including(17))
        assertEquals(listOf(5, 10), listOf(5, 10).including(10))
        assertEquals(listOf(5, 10), listOf(5, 10).including(null))
    }

    @Test
    fun `what is chosen before the first run is what the sync has`() =
        runBlocking {
            val phone = places.phone().id
            listOf("First", "Second").forEach { File(storage.root, it).mkdirs() }
            File(storage.root, "First/skip.tmp").writeText("x")
            File(storage.root, "First/keep.txt").writeText("x")
            val model = NewSyncModel(core, places, SyncFolder.Existing(phone, "First")) { one, two -> "$one and $two" }
            model.setOther(SyncFolder.Existing(phone, "Second"))
            model.setOptions {
                it
                    .onNetworks(listOf("Home"))
                    .copy(
                        filterText = "*.tmp",
                        maxFileSize = 7_000_000uL,
                        guardPercent = 17u,
                        trashDays = 12u,
                        conflictRule = ConflictRule.NEWEST_WINS,
                    )
            }
            model.start({})
            val made = withTimeout(30.seconds) { syncs.state.first { it.syncs.isNotEmpty() } }.syncs.single()
            val settings = made.sync.settings
            assertEquals("*.tmp", settings.filterText)
            assertEquals(7_000_000uL, settings.maxFileSize)
            assertEquals(17.toUByte(), settings.guardPercent)
            assertEquals(12u, settings.trashDays)
            assertEquals(ConflictRule.NEWEST_WINS, settings.conflictRule)
            assertEquals(listOf("Home"), settings.conditions?.wifiNames)
            assertTrue(settings.conditions!!.wifiOnly)
            syncs.run(made.sync.id)
            waitForStatus(made.sync.id, SyncStatus.UpToDate)
            assertEquals(listOf("keep.txt"), File(storage.root, "Second").list()!!.filterNot { it.startsWith(".") })
        }

    @Test
    fun `a sync moves up and down the list, and stays there`() =
        runBlocking {
            val phone = places.phone().id
            listOf("A", "B", "C", "D").forEach { File(storage.root, it).mkdirs() }
            val one = newSync(SyncFolder.Existing(phone, "A"), SyncFolder.Existing(phone, "B"))
            val two = newSync(SyncFolder.Existing(phone, "C"), SyncFolder.Existing(phone, "D"))
            withTimeout(30.seconds) { syncs.state.first { it.syncs.size == 2 } }
            syncs.move(two, -1)
            assertEquals(listOf(two, one), core.syncs().map { it.sync.id })
            syncs.move(two, -1)
            assertEquals("at the top it stays", listOf(two, one), core.syncs().map { it.sync.id })
            delay(50)
        }
}
