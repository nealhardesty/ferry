package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.DeviceEnvironment
import uniffi.ferry_ffi.DueRequest
import uniffi.ferry_ffi.NetworkKind
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.WakeKind
import java.io.File

/** What another app may ask (SPEC §21.2): only with leave and the key, and never past a guard. */
class AutomationTest : CoreFixture() {
    private val begun = mutableListOf<Long?>()
    private var busy = false
    private val nobody = ReplyTo(null, null)

    private fun automation() =
        Automation(core, syncs, MemorySecrets(), begin = { sync, _ ->
            if (!busy) begun += sync
            !busy
        })

    private suspend fun synced(files: Int): Long {
        val photos = File(storage.root, "Photos").apply { mkdirs() }
        repeat(files) { File(photos, "$it.txt").writeText("$it") }
        val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
        syncs.run(id)
        waitForStatus(id, SyncStatus.UpToDate)
        return id
    }

    private suspend fun asked(sync: Long?): Answer {
        core.reportEnvironment(DeviceEnvironment(NetworkKind.WIFI, null, true, false, emptyList(), 1uL shl 40))
        val report = core.runDueUntil(DueRequest(WakeKind.AUTOMATION, null, sync, inBackground = true)).wait()
        return if (sync == null) Answer.ofDue(report) else Answer.ofSync(report)
    }

    @Test
    fun `nothing is heeded without leave, nor without the key`() =
        runBlocking<Unit> {
            val one = automation()
            assertFalse(one.isAllowed())
            assertNull(one.take(Ask.EverythingDue, one.key(), nobody))
            assertNull(one.last.value)

            one.allow(true)
            val key = one.key()
            for (wrong in listOf(null, "", key.dropLast(1), key.uppercase() + "0")) {
                assertNull(one.take(Ask.EverythingDue, wrong, nobody))
                assertFalse(one.last.value!!.taken)
            }
            assertTrue(begun.isEmpty())
            assertNull(one.take(Ask.EverythingDue, key, nobody))
            assertEquals(listOf<Long?>(null), begun)
            assertTrue(one.last.value!!.taken)

            assertNotEquals(key, one.newKey())
            one.take(Ask.EverythingDue, key, nobody)
            assertFalse(one.last.value!!.taken)
            one.allow(false)
            one.take(Ask.EverythingDue, one.key(), nobody)
            assertEquals(1, begun.size)
        }

    @Test
    fun `a sync is asked for by its number, and what cannot run says why`() =
        runBlocking<Unit> {
            val id = synced(1)
            val one = automation()
            one.allow(true)
            val key = one.key()
            assertNull(one.take(Ask.Sync(id), key, nobody))
            assertEquals(listOf<Long?>(id), begun)
            busy = true
            assertEquals(Answer(Answer.WAITING, "running"), one.take(Ask.Sync(id), key, nobody))
            busy = false
            assertEquals(Answer(Answer.FAILED, "sync.unknown"), one.take(Ask.Sync(id + 99), key, nobody))
            assertEquals(Answer(Answer.FAILED, "request.unknown"), one.take(null, key, nobody))
            core.setSyncEnabled(id, false)
            assertEquals(Answer(Answer.FAILED, "sync.sync_disabled"), one.take(Ask.Sync(id), key, nobody))
            assertEquals(1, begun.size)
        }

    @Test
    fun `how a sync stands is told in codes`() =
        runBlocking<Unit> {
            val id = synced(1)
            syncs.state.first { it.loaded && it.syncs.isNotEmpty() }
            val one = automation()
            one.allow(true)
            val answer = one.take(Ask.Status(id), one.key(), nobody)!!
            assertEquals("up_to_date", answer.outcome)
            assertTrue(answer.lastRun!! > 0)
            val all = one.take(Ask.Status(null), one.key(), nobody)!!
            assertEquals(mapOf("up_to_date" to 1, "syncs" to 1), all.numbers)
        }

    @Test
    fun `a run that was asked for copies, and says how much`() =
        runBlocking<Unit> {
            val id = synced(1)
            assertEquals(Answer.NOTHING, asked(id).outcome)
            File(storage.root, "Photos/new.txt").writeText("new")
            val answer = asked(id)
            assertEquals(Answer.RAN, answer.outcome)
            assertEquals(1, answer.numbers["files"])
            assertEquals("new", File(storage.root, "Ferry/Photos/new.txt").readText())
        }

    @Test
    fun `a guard is not passed because an app asked`() =
        runBlocking<Unit> {
            val id = synced(40)
            repeat(39) { File(storage.root, "Photos/$it.txt").delete() }
            assertEquals(Answer.NEEDS_APPROVAL, asked(id).outcome)
            assertEquals(Answer.NEEDS_APPROVAL, asked(id).outcome)
            assertEquals(40, File(storage.root, "Ferry/Photos").listFiles()!!.count { it.extension == "txt" })
        }

    @Test
    fun `everything due takes those set to run when an app asks, and no other`() =
        runBlocking<Unit> {
            val id = synced(1)
            File(storage.root, "Photos/new.txt").writeText("new")
            assertEquals(Answer.NOTHING, asked(null).outcome)
            val settings = core.sync(id).sync.settings
            core.updateSync(id, settings.copy(triggers = settings.triggers + SyncTrigger.Automation))
            val answer = asked(null)
            assertEquals(Answer.RAN, answer.outcome)
            assertEquals(1, answer.numbers["ran"])
            assertTrue(File(storage.root, "Ferry/Photos/new.txt").exists())
        }

    @Test
    fun `only what is written down can be asked`() {
        assertEquals(Ask.Sync(3), Ask.of(Ask.SYNC, 3))
        assertNull(Ask.of(Ask.SYNC, null))
        assertEquals(Ask.Status(null), Ask.of(Ask.STATUS, null))
        assertNull(Ask.of("com.roadwaffle.ferry.action.DELETE", 3))
        assertNull(Ask.of(null, null))
    }
}
