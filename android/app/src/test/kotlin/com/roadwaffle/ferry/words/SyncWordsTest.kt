package com.roadwaffle.ferry.words

import com.roadwaffle.ferry.R
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.StandingState
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncRecord
import uniffi.ferry_ffi.SyncStanding
import uniffi.ferry_ffi.newSyncDraft

class SyncWordsTest {
    private fun overview(
        result: RunResult? = null,
        code: String? = null,
        detail: String? = null,
        enabled: Boolean = true,
        conflicts: ULong = 0u,
    ): SyncOverview {
        val settings = newSyncDraft("Photos", 1, listOf(2), SyncMode.TWO_WAY).copy(enabled = enabled)
        val counts = RunCounts(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u)
        val run = result?.let { RunRecord(1, 1, RunTrigger.MANUAL, 0, 1, it, detail, code, counts, false) }
        return SyncOverview(
            sync = SyncRecord(1, settings, false, 0, 0, 0),
            targets = emptyList(),
            lastRun = run,
            openConflicts = conflicts,
            issues = 0u,
            running = false,
            nextRunMs = null,
            skippingUnreadable = false,
        )
    }

    private fun standing(state: StandingState) =
        SyncStanding(1, state, null, null, null, false, null, "offline", null, null, false, null)

    private fun title(
        sync: SyncOverview,
        standing: SyncStanding? = null,
        running: Boolean = false,
    ) = SyncStatus.of(sync, standing, running).title()

    @Test
    fun `a sync's state, most urgent first`() {
        assertEquals(R.string.status_not_run, title(overview()))
        assertEquals(R.string.status_up_to_date, title(overview(RunResult.DONE)))
        assertEquals(R.string.status_problems, title(overview(RunResult.DONE, conflicts = 1u)))
        assertEquals(R.string.status_needs_approval, title(overview(RunResult.STOPPED_BY_GUARD)))
        assertEquals(R.string.status_off, title(overview(RunResult.DONE, enabled = false)))
        assertEquals(R.string.status_syncing, title(overview(enabled = false), running = true))
        assertEquals(R.string.status_overdue, title(overview(RunResult.DONE), standing(StandingState.OVERDUE)))
    }

    @Test
    fun `waiting is never called failed, and stopping is not a failure`() {
        assertEquals(R.string.waiting_locked, title(overview(RunResult.WAITING, detail = "locked: a vault")))
        assertEquals(R.string.waiting_offline, title(overview(RunResult.DONE), standing(StandingState.WAITING)))
        assertEquals(R.string.status_stopped, title(overview(RunResult.FAILED, code = "cancelled")))
        assertEquals(R.string.status_failed, title(overview(RunResult.FAILED, code = "auth")))
    }

    @Test
    fun `a code of its own is said before its kind`() {
        fun words(
            code: String,
            kind: ErrorKind,
        ) = problemFor(ErrorDetail(code, false, null, null), kind).headline
        assertEquals(R.string.error_tailscale, words("store.unreachable.tailscale_off", ErrorKind.UNREACHABLE))
        assertEquals(R.string.error_unreachable, words("store.unreachable.timeout", ErrorKind.UNREACHABLE))
        assertEquals(R.string.error_database, words("db.corrupt", ErrorKind.INTERNAL))
        ErrorKind.entries.forEach { words("anything", it) }
    }
}
