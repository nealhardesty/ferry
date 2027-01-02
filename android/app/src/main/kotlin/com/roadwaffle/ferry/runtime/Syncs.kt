package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.MOVING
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
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RunOutcome
import uniffi.ferry_ffi.RunProgress
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncRunInterface
import uniffi.ferry_ffi.SyncStanding
import uniffi.ferry_ffi.SyncTrigger
import java.util.concurrent.ConcurrentHashMap

/** A run under way, as far as the screens show it. */
data class LiveRun(
    val runId: Long,
    val done: ULong = 0u,
    val total: ULong = 0u,
    /** Between 0 and 1 once there is a plan; `null` while the folders are being compared. Never goes back. */
    val fraction: Float? = null,
    val file: String? = null,
    val bytesDone: ULong = 0u,
    val bytesTotal: ULong = 0u,
    /** Each of the other folders, in the order the run comes to them. */
    val pairs: List<LivePair> = emptyList(),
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
            bytesDone = progress.bytesDone,
            bytesTotal = progress.bytesTotal,
        )
    }
}

/** A folder that is between two places (SPEC §19.6). [isStuck]: it began, did not end, and waits for a person. */
data class Moving(
    val location: Long,
    val isStuck: Boolean = false,
)

data class SyncsState(
    val loaded: Boolean = false,
    val syncs: List<SyncOverview> = emptyList(),
    val standings: Map<Long, SyncStanding> = emptyMap(),
    /** Runs under way, by sync. */
    val live: Map<Long, LiveRun> = emptyMap(),
    /** Why a run did not even start, by sync, until the next one does. */
    val refused: Map<Long, FerryException> = emptyMap(),
    val moving: Moving? = null,
) {
    fun sync(id: Long): SyncOverview? = syncs.firstOrNull { it.sync.id == id }

    fun status(sync: SyncOverview): SyncStatus {
        val moved = moving?.takeIf { it.location in sync.ends }
        // What runs is being stopped for it.
        if (moved != null && sync.sync.id !in live && !sync.running) return SyncStatus.Moving(moved.isStuck)
        return SyncStatus.of(sync, standings[sync.sync.id], sync.sync.id in live)
    }

    /** How many need a look: a question to answer, or problems. */
    val needingALook: Int =
        syncs.count {
            when (val now = status(it)) {
                is SyncStatus.Moving -> now.isStuck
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

    /** Vaults that are being opened for one sync. */
    private val opening = ConcurrentHashMap<Long, Long>()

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
                follow(event.runId) { it.copy(file = event.path) }
            }

            is Event.SyncPairScanning -> {
                follow(event.runId) { it.hear(event) }
            }

            is Event.SyncPairFinished -> {
                follow(event.runId) { it.hear(event) }
            }

            is Event.SyncPairPlanned -> {
                follow(event.runId) { it.hear(event) }
                progress.trySend(Unit)
            }

            is Event.SyncItemFinished -> {
                follow(event.runId) { it.hear(event) }
                progress.trySend(Unit)
            }

            is Event.SyncItemProgress -> {
                progress.trySend(Unit)
            }

            is Event.SyncRunFinished -> {
                mutableState.update { it.copy(live = it.live - event.syncId) }
                reloads.trySend(Unit)
            }

            is Event.VaultUnlocked -> {
                val asked = opening.remove(event.vaultId)
                scope.launch { goOnUnlocked(except = asked) }
            }

            is Event.SyncsChanged, is Event.Missed, is Event.VaultLocked,
            is Event.ConnectionStateChanged, is Event.EnvironmentChanged,
            -> {
                reloads.trySend(Unit)
            }

            else -> {}
        }
    }

    private fun follow(
        runId: Long,
        change: (LiveRun) -> LiveRun,
    ) = mutableState.update { state ->
        val (sync, run) = state.live.entries.firstOrNull { it.value.runId == runId } ?: return@update state
        state.copy(live = state.live + (sync to change(run)))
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
        /** Why it did not run, a person's Stop included. What is refused is in [SyncsState.refused] too. */
        onRefused: (Exception) -> Unit = {},
        onEnded: (RunOutcome) -> Unit = {},
    ) = start(syncId, onRefused, onEnded) { core.startSync(syncId, RunTrigger.MANUAL) }

    /** Goes on with exactly the changes that were shown. */
    fun approve(
        syncId: Long,
        runId: Long,
        onRefused: (Exception) -> Unit = {},
        onEnded: (RunOutcome) -> Unit = {},
    ) = start(syncId, onRefused, onEnded) { core.approveRun(runId) }

    private fun start(
        syncId: Long,
        onRefused: (Exception) -> Unit,
        onEnded: (RunOutcome) -> Unit,
        start: () -> SyncRunInterface,
    ) {
        scope.launch {
            try {
                refuseMoving(syncId)
                onEnded(start().wait())
            } catch (error: Exception) {
                if (!error.isCancelled()) {
                    mutableState.update { it.copy(refused = it.refused + (syncId to error.asFerry())) }
                }
                onRefused(error)
            }
            reloads.trySend(Unit)
        }
    }

    /** No sync with this folder starts or is turned on until it is let go again with `null`. */
    fun hold(moving: Moving?) = mutableState.update { it.copy(moving = moving) }

    private suspend fun isMoving(syncId: Long): Boolean {
        val moving = state.value.moving ?: return false
        return moving.location in core.sync(syncId).ends
    }

    private suspend fun refuseMoving(syncId: Long) {
        if (isMoving(
                syncId,
            )
        ) {
            throw FerryException.Conflict(ErrorDetail(MOVING, false, null, "its folder is being moved"))
        }
    }

    /** On or off, by a person. */
    suspend fun turn(
        syncId: Long,
        on: Boolean,
    ) {
        refuseMoving(syncId)
        core.setSyncEnabled(syncId, on)
    }

    /** Other settings. A screen may have read them before the folder began to move: that does not turn it on. */
    suspend fun edit(
        syncId: Long,
        settings: SyncDraft,
    ) = core.updateSync(syncId, if (isMoving(syncId)) settings.copy(enabled = false) else settings)

    /** Puts a sync one place up or down in the list. */
    suspend fun move(
        syncId: Long,
        by: Int,
    ) {
        val order = core.syncs().map { it.sync.id }.toMutableList()
        val at = order.indexOf(syncId)
        val to = at + by
        if (at < 0 || to !in order.indices) return
        order.add(to, order.removeAt(at))
        core.reorderSyncs(order)
        reload()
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

    /** Somebody opens this vault for that sync, and starts it then: it must not start by itself as well. */
    fun opens(
        vaultId: Long,
        syncId: Long?,
    ) {
        if (syncId == null) opening.remove(vaultId) else opening[vaultId] = syncId
    }

    /** What runs when Ferry opens and waited for a vault runs now that it is open, as on an iPhone. */
    private suspend fun goOnUnlocked(except: Long?) {
        places.reload()
        reload()
        val now = state.value
        now.syncs
            .filter { it.sync.id != except }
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
