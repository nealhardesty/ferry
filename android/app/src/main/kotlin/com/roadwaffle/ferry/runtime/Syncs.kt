package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.asFerry
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.waitingCode
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RunOutcome
import uniffi.ferry_ffi.RunProgress
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncRunInterface
import uniffi.ferry_ffi.SyncStanding
import uniffi.ferry_ffi.SyncTrigger

/** A run under way, as far as the screens show it. */
data class LiveRun(
    val runId: Long,
    val done: ULong = 0u,
    val total: ULong = 0u,
    /** Between 0 and 1 once there is a plan; `null` while the folders are being compared. Never goes back. */
    val fraction: Float? = null,
    val file: String? = null,
) {
    fun with(progress: RunProgress): LiveRun {
        val finished = progress.done + progress.failed + progress.skipped
        // "Planned" are those not started yet, not all there are.
        val all = progress.planned + progress.running + finished
        if (all == 0uL) return this
        val now =
            if (progress.bytesTotal > 0u) {
                progress.bytesDone.toDouble() / progress.bytesTotal.toDouble()
            } else {
                finished.toDouble() / all.toDouble()
            }
        return copy(
            done = finished,
            total = all,
            fraction = maxOf(now.toFloat().coerceIn(0f, 1f), fraction ?: 0f),
        )
    }
}

data class SyncsState(
    val loaded: Boolean = false,
    val syncs: List<SyncOverview> = emptyList(),
    val standings: Map<Long, SyncStanding> = emptyMap(),
    /** Runs under way, by sync. */
    val live: Map<Long, LiveRun> = emptyMap(),
    /** Why a run did not even start, by sync, until the next one does. */
    val refused: Map<Long, FerryException> = emptyMap(),
) {
    fun sync(id: Long): SyncOverview? = syncs.firstOrNull { it.sync.id == id }

    fun status(sync: SyncOverview): SyncStatus = SyncStatus.of(sync, standings[sync.sync.id], sync.sync.id in live)

    /** How many need a look: a question to answer, or problems. */
    val needingALook: Int =
        syncs.count {
            when (status(it)) {
                SyncStatus.NeedsApproval, is SyncStatus.Failed, SyncStatus.Problems -> true
                else -> it.openConflicts > 0u
            }
        }
}

/** Every sync, what each is doing, and the ways to start and stop one. */
class Syncs(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
    private val places: Places,
) {
    private val mutableState = MutableStateFlow(SyncsState())
    val state: StateFlow<SyncsState> = mutableState.asStateFlow()

    // Many events ask for the same thing: one waiting request is enough.
    private val reloads = Channel<Unit>(Channel.CONFLATED)
    private val progress = Channel<Unit>(Channel.CONFLATED)

    fun begin() {
        scope.launch { events.collect(::hear) }
        scope.launch {
            for (request in reloads) reload()
        }
        scope.launch {
            for (request in progress) {
                measure()
                delay(PROGRESS_EVERY_MS)
            }
        }
        reloads.trySend(Unit)
    }

    internal val stopped = StoppedSyncs(core)

    private fun hear(event: Event) {
        stopped.hear(event)
        when (event) {
            is Event.SyncRunStarted -> {
                mutableState.update {
                    it.copy(
                        live = it.live + (event.syncId to LiveRun(event.runId)),
                        refused = it.refused - event.syncId,
                    )
                }
            }

            is Event.SyncItemStarted -> {
                mutableState.update { state ->
                    val (sync, run) =
                        state.live.entries.firstOrNull { it.value.runId == event.runId }
                            ?: return@update state
                    state.copy(live = state.live + (sync to run.copy(file = event.path)))
                }
            }

            is Event.SyncPairPlanned, is Event.SyncItemProgress, is Event.SyncItemFinished -> {
                progress.trySend(Unit)
            }

            is Event.SyncRunFinished -> {
                mutableState.update { it.copy(live = it.live - event.syncId) }
                reloads.trySend(Unit)
            }

            is Event.VaultUnlocked -> {
                scope.launch { goOnUnlocked() }
            }

            is Event.SyncsChanged, is Event.Missed, is Event.VaultLocked,
            is Event.ConnectionStateChanged, is Event.EnvironmentChanged,
            -> {
                reloads.trySend(Unit)
            }

            else -> {}
        }
    }

    suspend fun reload() {
        quietly {
            val syncs = core.syncs()
            val standings = core.syncStandings().associateBy { it.syncId }
            mutableState.update { state ->
                val running = syncs.filter { it.running }.map { it.sync.id }.toSet()
                state.copy(
                    loaded = true,
                    syncs = syncs,
                    standings = standings,
                    live =
                        state.live.filterKeys {
                            it in
                                running
                        },
                )
            }
        }
    }

    private suspend fun measure() {
        for ((sync, run) in state.value.live) {
            val now = runCatching { core.syncRunProgress(run.runId) }.getOrNull() ?: continue
            mutableState.update { state ->
                val current = state.live[sync] ?: return@update state
                state.copy(live = state.live + (sync to current.with(now)))
            }
        }
    }

    /** Starts a run by hand. */
    fun run(
        syncId: Long,
        onEnded: (RunOutcome) -> Unit = {},
    ) = follow(syncId, onEnded) { core.startSync(syncId, RunTrigger.MANUAL) }

    /** Goes on with exactly the changes that were shown. */
    fun approve(
        syncId: Long,
        runId: Long,
        onEnded: (RunOutcome) -> Unit = {},
    ) = follow(syncId, onEnded) { core.approveRun(runId) }

    private fun follow(
        syncId: Long,
        onEnded: (RunOutcome) -> Unit,
        start: () -> SyncRunInterface,
    ) {
        scope.launch {
            try {
                onEnded(start().wait())
            } catch (error: Exception) {
                if (!error.isCancelled()) {
                    mutableState.update { it.copy(refused = it.refused + (syncId to error.asFerry())) }
                }
            }
            reloads.trySend(Unit)
        }
    }

    /** Stops a run, whoever started it. What was copied stays. */
    fun stop(syncId: Long) =
        core.runningSyncs().filter { it.syncId() == syncId }.forEach {
            it.cancel()
            stopped.stopped(syncId)
        }

    /** Runs what asks to run when Ferry opens (SPEC §5.3). */
    fun opened() {
        quietly { core.runDue(appOpened = true) }
    }

    /** What runs when Ferry opens and waited for a vault runs now that it is open, as on an iPhone. */
    private suspend fun goOnUnlocked() {
        places.reload()
        reload()
        val now = state.value
        now.syncs
            .filter { SyncTrigger.OnOpen in it.sync.settings.triggers && it.sync.settings.enabled }
            .filter { sync ->
                val status = now.status(sync)
                status is SyncStatus.Waiting && waitingCode(status.detail) == "locked" &&
                    places.state.value.lockedVault(sync) == null
            }.forEach { quietly { core.startSync(it.sync.id, RunTrigger.ON_OPEN) } }
    }

    /** The two sides as a person knows them; several others are counted by the caller. */
    fun names(
        sync: SyncOverview,
        removed: String,
    ): SideNames {
        val known = places.state.value
        return SideNames(
            first = known.name(sync.sync.settings.hubLocationId, removed),
            other = sync.targets.firstOrNull()?.let { known.name(it.locationId, removed) } ?: removed,
        )
    }

    private companion object {
        const val PROGRESS_EVERY_MS = 250L
    }
}
