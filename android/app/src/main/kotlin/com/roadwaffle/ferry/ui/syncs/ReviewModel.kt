package com.roadwaffle.ferry.ui.syncs

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.runtime.Syncs
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.PairOutcome
import uniffi.ferry_ffi.PairPlan
import uniffi.ferry_ffi.PendingApproval
import uniffi.ferry_ffi.PendingGuard
import uniffi.ferry_ffi.PlanItemRecord
import uniffi.ferry_ffi.RunOutcome
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.SyncAction
import uniffi.ferry_ffi.SyncPreviewInterface

/** What running the changes on screen came to. */
sealed interface ReviewEnding {
    data class Ran(
        val run: RunRecord,
    ) : ReviewEnding

    /** The plan was another one by then: nothing was done. */
    data object Moved : ReviewEnding
}

data class ReviewState(
    /** The run that stopped and waits for a yes, with what it stopped for. */
    val pending: PendingApproval? = null,
    /** The plan for each of the other folders; `null` until both sides have been read. */
    val pairs: List<PairPlan>? = null,
    /** The folder whose files are listed. */
    val pairId: Long? = null,
    val changesOnly: Boolean = true,
    /** One kind of action only. */
    val action: SyncAction? = null,
    val items: List<PlanItemRecord> = emptyList(),
    /** How many there are in all, whatever the kind. */
    val total: UInt = 0u,
    /** Where the next page begins; `null` at the end. */
    val next: UInt? = null,
    /** Every pair agrees already. */
    val isEmpty: Boolean = false,
    val loading: Boolean = true,
    /** Another choice of files is being looked for. */
    val listing: Boolean = false,
    /** What is on screen was started from here and is not over. */
    val working: Boolean = false,
    val ending: ReviewEnding? = null,
    /** Why the changes cannot be listed. */
    val problem: Problem? = null,
    /** Why they could not be made. */
    val failed: Problem? = null,
) {
    val pair: PairPlan? = pairs?.firstOrNull { it.pairId == pairId }

    /** Nothing is listed until a vault is opened. */
    val needsVault: Boolean = problem?.code == "vault.locked"
    val firstRun: Boolean = pairs.orEmpty().any { it.firstRun }
    val allWaiting: Boolean = pairs.orEmpty().let { all -> all.isNotEmpty() && all.all { it.waiting != null } }

    private val guards: List<PendingGuard> =
        pending?.guards
            ?: pairs.orEmpty().flatMap { pair -> pair.guards.map { PendingGuard(pair.pairId, pair.locationId, it) } }

    val needsApproval: Boolean = guards.isNotEmpty() || pending != null

    /** Every reason is said. But "the sync changed since it last ran" would be untrue of one that never ran. */
    val stops: List<PendingGuard> = guards.filterNot { firstRun && it.guard.code == "needs_preview" }

    /** Whether there is something to run, and nothing under way that does it. */
    val canRun: Boolean = pairs != null && !loading && !working && !allWaiting && (needsApproval || !isEmpty)

    /** The kinds of action this folder's plan has, from its own numbers and from what is listed. */
    fun actions(useTrash: Boolean): List<SyncAction> {
        val plan = pair ?: return emptyList()
        val has = items.map { it.action }.toMutableSet()
        with(plan.summary) {
            if (copyToTarget + copyToHub > 0u) has += SyncAction.COPY
            if (removesOnTarget + removesOnHub > 0u && SyncAction.DELETE !in has) {
                has += if (useTrash) SyncAction.TRASH else SyncAction.DELETE
            }
            if (renames > 0u) has += SyncAction.RENAME
            if (createDirs > 0u) has += SyncAction.CREATE_DIR
            if (removeDirs > 0u) has += SyncAction.REMOVE_DIR
            if (conflicts > 0u) has += SyncAction.CONFLICT
            if (skips > 0u) has += SyncAction.SKIP
        }
        action?.let { has += it }
        return SyncAction.entries.filter { it in has }
    }
}

/**
 * Whether every reason a run stopped for was among those shown, with no more removals than shown: only then may what
 * was agreed to on screen go ahead (SPEC §6.9).
 */
fun covered(
    stopped: List<PairOutcome>,
    shown: List<PairPlan>,
): Boolean =
    stopped.all { pair ->
        val seen = shown.firstOrNull { it.pairId == pair.pairId }?.guards.orEmpty()
        pair.guards.all { now ->
            seen.any { it.code == now.code && it.side == now.side && (now.removes ?: 0u) <= (it.removes ?: 0u) }
        }
    }

/** What a run would do now, why one stopped to ask when one did, and what came of letting it (SPEC §6.9, §16.2). */
class ReviewModel(
    private val core: CoreInterface,
    private val syncId: Long,
    events: Flow<Event> = emptyFlow(),
) : ViewModel() {
    private val mutableState = MutableStateFlow(ReviewState())
    val state: StateFlow<ReviewState> = mutableState.asStateFlow()
    private var preview: SyncPreviewInterface? = null
    private var loading: Job? = null

    /** Nobody is looking any more: a question that comes now has to find the person. */
    private var left = false

    init {
        load()
        viewModelScope.launch {
            // A vault that was opened meanwhile: the folders can be read now.
            events.collect {
                val now = state.value
                when (it) {
                    is Event.VaultUnlocked -> {
                        if (now.pairs.isWaiting() || now.needsVault) load()
                    }

                    // The names in it leave the screen with its keys.
                    is Event.VaultLocked -> {
                        if (!now.working) load()
                    }

                    else -> {}
                }
            }
        }
    }

    private fun List<PairPlan>?.isWaiting() = orEmpty().any { it.waiting != null }

    /** Reads both folders again. What was listed stays until the new plan is there. */
    fun load() {
        loading?.cancel()
        mutableState.update { it.copy(loading = true, problem = null) }
        loading =
            viewModelScope.launch {
                try {
                    val fresh = core.previewSync(syncId)
                    val pairs = fresh.pairs()
                    // What a stopped run recorded. Reading it starts nothing.
                    var pending: PendingApproval? = null
                    quietly { pending = core.pendingApprovalDetail(syncId) }
                    preview = fresh
                    mutableState.update { now ->
                        val pair =
                            pairs.firstOrNull { it.pairId == now.pairId }
                                ?: pairs.firstOrNull { it.waiting == null }
                                ?: pairs.firstOrNull()
                        now.copy(
                            pending = pending,
                            pairs = pairs,
                            pairId = pair?.pairId,
                            isEmpty = fresh.isEmpty(),
                            action = null,
                        )
                    }
                    list(more = false)
                    mutableState.update { it.copy(loading = false) }
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (error: Exception) {
                    mutableState.update { it.copy(loading = false, pairs = null, problem = error.problem()) }
                }
            }
    }

    fun show(pairId: Long) = list { it.copy(pairId = pairId, action = null) }

    fun changesOnly(on: Boolean) = list { it.copy(changesOnly = on, action = null) }

    fun only(action: SyncAction?) = list { it.copy(action = action) }

    fun more() {
        viewModelScope.launch { list(more = true) }
    }

    private fun list(change: (ReviewState) -> ReviewState) {
        // What was listed for the other choice is not this one's.
        mutableState.update { change(it).copy(items = emptyList(), next = null, listing = true) }
        viewModelScope.launch { list(more = false) }
    }

    /** One page of what is chosen. A filter reads on until it has a page of its own, or there is no more. */
    private suspend fun list(more: Boolean) {
        val from = preview ?: return
        val asked = state.value
        val pairId = asked.pairId ?: return
        var next: UInt? = if (more) asked.next ?: return else 0u
        var total = 0u
        // Neither is a change, and both are worth finding.
        val changesOnly = asked.changesOnly && asked.action !in listOf(SyncAction.SKIP, SyncAction.CONFLICT)
        val found = mutableListOf<PlanItemRecord>()
        withContext(Dispatchers.Default) {
            while (next != null && found.size < PAGE) {
                val page = from.items(pairId, next!!, PAGE.toUInt(), changesOnly)
                found += page.items.filter { it.isA(asked.action) }
                next = page.nextOffset
                total = page.total
            }
        }
        mutableState.update {
            val same =
                preview === from && it.pairId == asked.pairId && it.changesOnly == asked.changesOnly &&
                    it.action == asked.action && it.next == asked.next
            // Something else was chosen meanwhile, and lists for itself.
            if (same) {
                it.copy(
                    items = if (more) it.items + found else found,
                    total = total,
                    next = next,
                    listing = false,
                )
            } else {
                it
            }
        }
    }

    private fun PlanItemRecord.isA(wanted: SyncAction?) =
        wanted == null || action == wanted || (wanted == SyncAction.CONFLICT && conflictKind != null)

    /**
     * Runs what is on screen, in place. A run that waits is approved as it is. Otherwise one is started: if it stops
     * for reasons that were all shown it goes on, and if it stops for another, nothing was done and the changes are
     * shown anew. [onAsks] shows that question when the screen has been left by then.
     */
    fun go(
        syncs: Syncs,
        onAsks: () -> Unit,
    ) {
        val asked = state.value
        if (!asked.canRun) return
        mutableState.update { it.copy(working = true, ending = null, failed = null) }
        val shown = asked.pairs.orEmpty()

        fun end(ended: RunOutcome) {
            val moved = ended.needsApproval
            if (moved && left) onAsks()
            mutableState.update {
                it.copy(working = false, ending = if (moved) ReviewEnding.Moved else ReviewEnding.Ran(ended.run))
            }
            load()
        }

        fun refuse(error: Exception) {
            // It was approved elsewhere, or ran meanwhile: the changes read again are the news.
            val silent = error.isCancelled() || error.problem().code == NOT_STOPPED
            mutableState.update { it.copy(working = false, failed = if (silent) null else error.problem()) }
            load()
        }

        fun approve(runId: Long) = syncs.approve(syncId, runId, ::refuse, ::end)
        asked.pending?.let { return approve(it.run.id) }
        syncs.run(syncId, ::refuse) { ended ->
            if (ended.needsApproval && covered(ended.pairs, shown)) approve(ended.run.id) else end(ended)
        }
    }

    fun failureSeen() = mutableState.update { it.copy(failed = null) }

    override fun onCleared() {
        left = true
    }

    private companion object {
        const val PAGE = 100
        const val NOT_STOPPED = "sync.not_stopped"
    }
}
