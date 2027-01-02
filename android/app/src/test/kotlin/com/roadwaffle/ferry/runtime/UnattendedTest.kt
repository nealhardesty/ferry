package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.ui.syncs.with
import com.roadwaffle.ferry.ui.syncs.withSchedule
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.approvalWords
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.DeviceEnvironment
import uniffi.ferry_ffi.DueRequest
import uniffi.ferry_ffi.NetworkKind
import uniffi.ferry_ffi.NoticeKind
import uniffi.ferry_ffi.SyncConditions
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.WakeKind
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** What Ferry does with nobody there: what it asks Android for, and that the guards hold. */
class UnattendedTest : CoreFixture() {
    private val wake = DueRequest(WakeKind.BACKGROUND_PROCESSING, null, null, inBackground = true)
    private val everyQuarter = SyncTrigger.Every(15u)

    private fun power(on: Boolean) =
        core.reportEnvironment(DeviceEnvironment(NetworkKind.WIFI, null, on, false, emptyList(), 1uL shl 40))

    /** A sync of Photos, with this many files, that has run once. */
    private suspend fun synced(files: Int): Long {
        val photos = File(storage.root, "Photos").apply { mkdirs() }
        repeat(files) { File(photos, "$it.txt").writeText("$it") }
        val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
        syncs.run(id)
        waitForStatus(id, SyncStatus.UpToDate)
        return id
    }

    private suspend fun change(
        id: Long,
        triggers: List<SyncTrigger>,
        conditions: SyncConditions? = null,
    ) = core.updateSync(
        id,
        core
            .sync(id)
            .sync.settings
            .copy(triggers = triggers, conditions = conditions),
    )

    @Test
    fun `a schedule is asked for when it is due, and nothing without one`() =
        runBlocking {
            power(true)
            val id = synced(1)
            change(id, listOf(SyncTrigger.Manual))
            assertFalse(core.syncStandings().single().runsInBackground)
            assertNull(WakePlan.of(core.dueReport(wake), any = false).delay(0))

            change(id, listOf(SyncTrigger.Manual, everyQuarter))
            assertTrue(core.syncStandings().single().runsInBackground)
            val now = System.currentTimeMillis()
            val minutes = WakePlan.of(core.dueReport(wake), any = true).delay(now)!! / 60_000.0
            assertTrue("in $minutes minutes", minutes in 13.0..15.1)
        }

    @Test
    fun `an overdue wake is asked for in a minute, never at once`() =
        assertEquals(WakePlan.SOONEST_MS, WakePlan(any = true, at = 5).delay(now = 1_000_000))

    @Test
    fun `a sync that waits for power is not run, and Android is asked for power`() =
        runBlocking {
            power(false)
            val photos = File(storage.root, "Photos").apply { mkdirs() }
            File(photos, "a.txt").writeText("a")
            val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
            change(id, listOf(everyQuarter), SyncConditions(false, emptyList(), true, false, false))

            val waited = core.runDueUntil(wake).wait()
            assertEquals("not_charging", waited.ran.single().detail)
            assertFalse(File(storage.root, "Ferry/Photos/a.txt").exists())
            // The first wake says it one way and the next another: Android is asked for power after both.
            val again = core.runDueUntil(wake).wait()
            assertTrue(again.ran.isEmpty())
            listOf(waited, again).forEach { report ->
                val plan = WakePlan.of(report, any = true)
                assertTrue(plan.onPower)
                assertFalse(plan.onNetwork || plan.onWifi)
            }

            power(true)
            assertEquals(
                1,
                core
                    .runDueUntil(wake)
                    .wait()
                    .ran.size,
            )
            assertEquals("a", File(storage.root, "Ferry/Photos/a.txt").readText())
        }

    @Test
    fun `with nobody there, a run that would remove many files stops, changes nothing and says so once`() =
        runBlocking {
            power(true)
            val id = synced(40)
            change(id, listOf(SyncTrigger.OnChange(1u)))
            val copy = File(storage.root, "Ferry/Photos")
            repeat(39) { File(storage.root, "Photos/$it.txt").delete() }

            core.noteChanged(
                core
                    .sync(id)
                    .sync.settings.hubLocationId,
            )
            waitForStatus(id, SyncStatus.NeedsApproval)
            assertEquals(40, copy.list()!!.count { it.endsWith(".txt") })
            val notice = core.takeNotices(20u).single()
            assertEquals(NoticeKind.NEEDS_APPROVAL, notice.kind)
            assertEquals(R.string.notice_guard_deletes, approvalWords(notice.detail))

            // Another wake does not run it again, and there is nothing more to tell.
            assertTrue(
                core
                    .runDueUntil(wake)
                    .wait()
                    .ran
                    .isEmpty(),
            )
            assertTrue(core.takeNotices(20u).isEmpty())
            assertEquals(40, copy.list()!!.count { it.endsWith(".txt") })
        }

    @Test
    fun `time that runs out loses nothing, and the next wake goes on`() =
        runBlocking {
            power(true)
            val id = synced(1)
            repeat(400) { File(storage.root, "Photos/more$it.bin").writeBytes(ByteArray(200_000)) }
            change(id, listOf(everyQuarter))
            val run = core.runDueUntil(wake.copy(syncId = id))
            delay(150)
            run.expire()
            run.wait()
            core.runDueUntil(wake.copy(syncId = id)).wait()
            val copy = File(storage.root, "Ferry/Photos")
            withTimeout(30.seconds) { while (copy.list()!!.count { it.endsWith(".bin") } < 400) delay(50) }
            assertTrue(copy.listFiles()!!.filter { it.extension == "bin" }.all { it.length() == 200_000L })
        }

    @Test
    fun `a sync has one schedule, whatever else starts it`() {
        val usual = listOf(SyncTrigger.Manual, SyncTrigger.OnOpen)
        val nightly = SyncTrigger.Daily(2u, 0u)
        assertEquals(usual + nightly, (usual + everyQuarter).withSchedule(nightly))
        assertEquals(usual, (usual + everyQuarter).withSchedule(null))
        val outside = SyncTrigger.Cron("0 3 * * 1")
        assertEquals(
            "one set outside the app stays",
            usual + outside + nightly,
            (usual + outside).withSchedule(nightly),
        )
        assertEquals(usual + outside, (usual + outside + nightly).withSchedule(null))
        assertEquals(listOf<SyncTrigger>(SyncTrigger.Manual), usual.with(SyncTrigger.OnOpen, false))
        assertEquals(usual, usual.with(SyncTrigger.OnOpen, true))
    }
}
