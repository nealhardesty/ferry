package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.week
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.ferry_ffi.DueRan
import uniffi.ferry_ffi.DueReport
import uniffi.ferry_ffi.DueWaiting
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import java.io.File

class WakeLogTest {
    @get:Rule val temporary = TemporaryFolder()
    private val file by lazy { File(temporary.root, "background/wakes.jsonl") }
    private val wifi = WakeEntry.Device("wifi", wifiNamed = false, onPower = true, saver = false)

    private fun report() =
        DueReport(
            startedMs = 10,
            endedMs = 20,
            ran =
                listOf(
                    DueRan(
                        7,
                        1,
                        RunTrigger.SCHEDULED,
                        RunResult.DONE,
                        null,
                        null,
                        cutOff = false,
                        needsApproval = false,
                        RunCounts(2u, 1u, 0u, 0u, 0u, 0u, 0u, 100u, 50u),
                    ),
                ),
            waiting = listOf(DueWaiting(8, RunTrigger.SCHEDULED, "wifi", 5, 99)),
            cutOff = false,
            nextWakeMs = 500,
            wantsPower = false,
            wantsNetwork = true,
            noticesWaiting = 0u,
        )

    @Test
    fun `what a wake did is there after Ferry was closed`() {
        val log = WakeLog(file)
        val entry = log.begin(WakeSource.REGULAR, wifi, now = 1000)
        log.change(
            entry.id,
        ) { it.with(report(), mapOf(7L to "Photos", 8L to "Notes")).copy(endedMs = 1500, held = true) }

        val kept = WakeLog(file).entries().single()
        assertEquals(500L, kept.tookMs)
        assertEquals(listOf("Photos" to "done"), kept.ran.map { it.name to it.result })
        assertEquals(listOf("Notes" to "wifi"), kept.waiting.map { it.name to it.reason })
        assertEquals(wifi, kept.device)
        assertTrue(kept.held)
        assertFalse(kept.wasIdle)
    }

    @Test
    fun `one that never ended is told by why the process did`() {
        val first = WakeLog(file)
        first.begin(WakeSource.NEXT, null, now = 1000)
        val done = first.begin(WakeSource.REGULAR, null, now = 2000)
        first.change(done.id) { it.copy(endedMs = 2100) }

        val next = WakeLog(file)
        // Newest first, as Android gives them: the one before the wake has nothing to do with it.
        next.settle(listOf(ProcessExit(9000, 6), ProcessExit(3000, 3), ProcessExit(500, 4)))
        assertEquals(listOf(3, null), WakeLog(file).entries().map { it.exit })
        assertNull(next.entries().first().tookMs)
    }

    @Test
    fun `the log gets numbers and codes, and never the name of a sync`() {
        val entry =
            WakeEntry(
                1,
                WakeSource.WIFI,
                1000,
            ).with(report(), mapOf(7L to "Divorce", 8L to "Clinic")).copy(endedMs = 1200)
        assertEquals("wake wifi, 1 ran, 1 waited, 200 ms", entry.note())
    }

    @Test
    fun `why Android stopped it belongs to the one under way`() {
        val log = WakeLog(file)
        val over = log.begin(WakeSource.REGULAR, null, now = 1)
        log.change(over.id) { it.copy(endedMs = 2) }
        log.begin(WakeSource.REGULAR, null, now = 3)
        log.begin(WakeSource.NEXT, null, now = 4)
        log.stopped(WakeSource.REGULAR, 10)
        assertEquals(listOf(null, 10, null), log.entries().map { it.stop })
    }

    @Test
    fun `it keeps the newest, in a file that does not grow for ever`() {
        val log = WakeLog(file)
        repeat(WakeLog.LIMIT * 3) { log.begin(WakeSource.REGULAR, null, now = it.toLong() + 1) }
        assertEquals(WakeLog.LIMIT, log.entries().size)
        assertTrue(file.readLines().size <= WakeLog.LIMIT * 2)
        val again = WakeLog(file).entries()
        assertEquals(WakeLog.LIMIT, again.size)
        assertEquals(WakeLog.LIMIT * 3L, again.last().startedMs)
    }

    @Test
    fun `a line cut short loses itself alone, and a cleared list stays clear`() {
        val log = WakeLog(file)
        val one = log.begin(WakeSource.REGULAR, null, now = 1)
        file.appendText("{\"id\":2,\"sour")
        assertEquals(1, WakeLog(file).entries().size)
        log.clear()
        // The wake that was under way while the list was cleared does not come back.
        assertNull(log.change(one.id) { it.copy(endedMs = 9) })
        assertTrue(WakeLog(file).entries().isEmpty())
    }

    @Test
    fun `each piece of work has its name, and a notification's own button another`() {
        assertEquals(WakeSource.REGULAR, WakeSource.of(Background.REGULAR))
        assertEquals(WakeSource.ASKED, WakeSource.of(Background.ASKED))
        assertEquals(WakeSource.NOTICE, WakeSource.of("${Background.ASKED}.7"))
        assertEquals(WakeSource.APP, WakeSource.of(Background.automationName(7)))
        assertEquals(WakeSource.APP, WakeSource.of(Background.automationName(null)))
        assertEquals(WakeSource.TEST, WakeSource.of(Background.TEST))
    }

    @Test
    fun `the week is counted without the button's own`() {
        val day = 86_400_000L
        val now = 30 * day
        val ran = listOf(WakeEntry.Ran(1, "a", "done"))
        val entries =
            listOf(
                WakeEntry(1, WakeSource.REGULAR, now - 8 * day, now),
                WakeEntry(2, WakeSource.REGULAR, now - day, now, ran = ran),
                WakeEntry(3, WakeSource.REGULAR, now - day, now),
                WakeEntry(4, WakeSource.REGULAR, now - day, stop = 10),
                WakeEntry(5, WakeSource.TEST, now - day, now, ran = ran),
            )
        assertEquals(Triple(1, 1, 1), week(entries, now))
    }
}
