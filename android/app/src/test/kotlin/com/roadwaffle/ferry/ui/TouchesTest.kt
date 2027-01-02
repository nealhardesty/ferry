package com.roadwaffle.ferry.ui

import com.roadwaffle.ferry.ui.common.sway
import com.roadwaffle.ferry.ui.transfers.arrived
import com.roadwaffle.ferry.ui.wide.Key
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.ferry_ffi.ClashPolicy
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.TransferKind
import uniffi.ferry_ffi.TransferPhase
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferState

class TouchesTest {
    private fun job(
        id: Long,
        state: TransferState,
    ) = TransferRecord(
        id,
        TransferKind.COPY,
        state,
        TransferPhase.entries.first(),
        null,
        listOf("a"),
        null,
        null,
        ClashPolicy.entries.first(),
        0u,
        null,
        0u,
        null,
        null,
        null,
        null,
        null,
        null,
        0,
        null,
        null,
        false,
    )

    @Test
    fun `a sync that fails again by itself is news once, and always when it was asked for`() {
        val runs = RunNews()

        fun run(
            trigger: RunTrigger,
            result: RunResult,
        ): Boolean {
            runs.began(1, trigger)
            return runs.ended(1, result)
        }
        val itself = RunTrigger.entries.first { it != RunTrigger.MANUAL }
        assertEquals(true, run(itself, RunResult.FAILED))
        assertEquals(false, run(itself, RunResult.FAILED))
        assertEquals(true, run(RunTrigger.MANUAL, RunResult.FAILED))
        assertEquals(false, run(itself, RunResult.FAILED))
        assertEquals(true, run(itself, RunResult.DONE))
        assertEquals(true, run(itself, RunResult.DONE))
        assertEquals(true, run(itself, RunResult.FAILED))
    }

    @Test
    fun `a transfer is news when it begins and once when it ends`() {
        val running = listOf(job(1, TransferState.RUNNING))
        val done = listOf(job(1, TransferState.DONE))
        assertEquals(listOf(1L), TransferNews.of(emptyList(), running).begun.map { it.id })
        assertEquals(emptyList<Long>(), TransferNews.of(running, running).begun.map { it.id })
        assertEquals(listOf(1L), TransferNews.of(running, done).ended.map { it.id })
        assertEquals(emptyList<Long>(), TransferNews.of(done, done).ended.map { it.id })
    }

    @Test
    fun `what failed is not counted among what arrived`() {
        val three = job(1, TransferState.FAILED).copy(filesDone = 3u)
        assertEquals(1uL, three.arrived(2u))
        assertEquals("a folder's own failure counts no file", 0uL, three.arrived(9u))
        assertEquals("Ferry was closed since", null, three.arrived(null))
        assertEquals(3uL, job(1, TransferState.DONE).copy(filesDone = 3u).arrived(null))
    }

    @Test
    fun `one that is over at once is heard ending and never beginning`() {
        val news = TransferNews.of(emptyList(), listOf(job(2, TransferState.FAILED)))
        assertEquals(0, news.begun.size)
        assertEquals(1, news.ended.size)
    }

    @Test
    fun `what was stopped by hand or waits is not felt`() {
        assertEquals(Felt.WELL, Felt.of(RunResult.DONE))
        assertEquals(Felt.BADLY, Felt.of(RunResult.STOPPED_BY_GUARD))
        assertEquals(null, Felt.of(RunResult.WAITING))
        assertEquals(null, Felt.of(TransferState.CANCELLED))
        assertEquals(Felt.BADLY, Felt.of(TransferState.FAILED))
    }

    @Test
    fun `no two keys are the same, in a text or outside one`() {
        for (keys in Key.entries.partition { it in Key.TEXT }.toList()) {
            assertEquals(keys.size, keys.distinctBy { it.code to it.modifiers }.size)
        }
    }

    @Test
    fun `the little ferry goes there and back`() {
        assertEquals(0f, sway(0f), 0.001f)
        assertEquals(1f, sway(1.6f), 0.001f)
        assertEquals(0f, sway(3.2f), 0.001f)
    }
}
