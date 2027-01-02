package com.roadwaffle.ferry.ui.syncs

import android.content.Context
import android.text.format.DateUtils
import androidx.annotation.PluralsRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.connections.OpenTailscale
import com.roadwaffle.ferry.ui.connections.waitsForTailscale
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.moment
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.waitingAdvice
import com.roadwaffle.ferry.words.waitingWords
import com.roadwaffle.ferry.words.words
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.PairOutcome
import uniffi.ferry_ffi.RunItemRecord
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncItemState
import uniffi.ferry_ffi.SyncOverview
import androidx.compose.foundation.layout.Row as Across
import com.roadwaffle.ferry.ui.common.Row as ListRow

enum class RunFilter(
    val words: Int,
    val state: SyncItemState?,
) {
    ALL(R.string.run_all, null),
    FAILED(R.string.run_only_failed, SyncItemState.FAILED),
    SKIPPED(R.string.run_only_skipped, SyncItemState.SKIPPED),
}

data class RunState(
    val run: RunRecord? = null,
    /** How it ended in each folder. Empty for a run that never reached them. */
    val pairs: List<PairOutcome> = emptyList(),
    val filter: RunFilter = RunFilter.ALL,
    val items: List<RunItemRecord>? = null,
    val next: Long? = null,
    val problem: Problem? = null,
)

/** One run, file by file (SPEC §16.2, "Run detail"). */
class RunModel(
    private val core: CoreInterface,
    private val runId: Long,
) : ViewModel() {
    private val mutableState = MutableStateFlow(RunState())
    val state: StateFlow<RunState> = mutableState.asStateFlow()

    fun load() =
        attempt {
            val run = core.syncRun(runId)
            val pairs = core.syncRunPairs(runId)
            mutableState.update { it.copy(run = run, pairs = pairs, problem = null) }
            read(null)
        }

    fun show(filter: RunFilter) {
        mutableState.update { it.copy(filter = filter) }
        attempt { read(null) }
    }

    fun more() = state.value.next?.let { attempt { read(it) } }

    private suspend fun read(after: Long?) {
        val filter = state.value.filter
        val page = core.syncRunItems(runId, filter.state, null, after, PAGE)
        mutableState.update {
            // Another filter was chosen meanwhile, and reads for itself.
            if (it.filter != filter) return@update it
            it.copy(items = if (after == null) page.items else it.items.orEmpty() + page.items, next = page.next)
        }
    }

    private fun attempt(work: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                work()
            } catch (stopped: CancellationException) {
                throw stopped
            } catch (error: Exception) {
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    private companion object {
        const val PAGE = 100u
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RunScreen(
    ferry: Ferry,
    syncId: Long,
    runId: Long,
    onBack: () -> Unit,
    onReview: () -> Unit,
    onConflicts: () -> Unit,
) {
    val act = rememberSyncStarter(ferry)
    val model = viewModel(key = "run-$runId") { RunModel(ferry.core, runId) }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val removed = stringResource(R.string.place_removed)
    val sync = syncs.sync(syncId)
    val names = sync?.let { ferry.syncs.names(it, removed) } ?: SideNames(removed, removed)
    val live = syncs.live[syncId]?.takeIf { it.runId == runId }
    // Read again when it ends: what it did is only known then.
    LaunchedEffect(live == null) { model.load() }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.run_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val run = state.run
        if (run == null) {
            val problem = state.problem ?: return@Scaffold Waiting(Modifier.padding(padding))
            return@Scaffold ProblemRow(problem, Modifier.padding(padding))
        }
        LazyColumn(Modifier.padding(padding).testTag("run"), contentPadding = readable()) {
            item {
                ListRow(
                    title = run.headline(context, live != null),
                    icon = run.icon(live != null),
                    detail =
                        listOfNotNull(
                            moment(context, run.startedMs),
                            stringResource(run.trigger.words()),
                            run.took()?.let { DateUtils.formatElapsedTime(it / DateUtils.SECOND_IN_MILLIS) },
                        ).joinToString(" · "),
                    modifier = Modifier.testTag("run-result"),
                )
                val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)
                if (live != null) {
                    LiveProgress(live, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                    LivePairs(live) { placeName(places, sync, it) }
                    OutlinedButton({ ferry.syncs.stop(syncId) }, wide) { Text(stringResource(R.string.stop)) }
                    TurnOffStopped(ferry, sync)
                } else {
                    Ending(run, sync?.let { SyncStart.of(it, syncs, places) }, {
                        sync?.let { one ->
                            act(one, it)
                        }
                    }, onReview)
                    val conflicts = sync?.openConflicts?.toInt() ?: 0
                    if (run.result == RunResult.DONE_WITH_ISSUES && conflicts > 0) {
                        ListRow(
                            title = pluralStringResource(R.plurals.conflicts_to_resolve, conflicts, conflicts),
                            icon = R.drawable.ic_fork_right,
                            tint = MaterialTheme.colorScheme.tertiary,
                            onClick = onConflicts,
                        )
                    }
                }
            }
            if (live != null) return@LazyColumn
            if (run.result != RunResult.WAITING && run.result != RunResult.STOPPED_BY_GUARD) {
                item {
                    SectionTitle(R.string.run_did)
                    Counts(run, names)
                }
            }
            if (state.pairs.size > 1) {
                item { SectionTitle(R.string.run_places) }
                items(state.pairs, key = { "pair-${it.pairId}" }) { pair ->
                    ListRow(
                        title = placeName(places, sync, pair.pairId),
                        icon = pair.result.icon(),
                        detail = pair.words(context, run.wasStopped),
                    )
                }
            }
            files(state, run, model, context) { pairId ->
                names.copy(other = if (sync == null) names.other else placeName(places, sync, pairId))
            }
        }
    }
}

private fun LazyListScope.files(
    state: RunState,
    run: RunRecord,
    model: RunModel,
    context: Context,
    names: @Composable (Long) -> SideNames,
) {
    val items = state.items ?: return
    if (items.isEmpty() && state.filter == RunFilter.ALL) {
        if (run.itemsPruned) item { Note(stringResource(R.string.run_pruned)) }
        return
    }
    item {
        SectionTitle(R.string.run_files)
        Across(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
            for (filter in RunFilter.entries) {
                FilterChip(state.filter == filter, { model.show(filter) }, { Text(stringResource(filter.words)) })
            }
        }
        if (items.isEmpty()) Note(stringResource(R.string.run_none))
    }
    items(items, key = { "item-${it.id}" }) { item ->
        val failed = item.state == SyncItemState.FAILED
        val why = item.errorCode?.takeIf { failed || item.state == SyncItemState.SKIPPED }
        ListRow(
            title = item.path,
            icon = if (failed) R.drawable.ic_error else R.drawable.ic_draft,
            tint = if (failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
            detail =
                listOfNotNull(
                    item.words(context, names(item.pairId)),
                    why?.let { stringResource(issueWords(it).first) },
                    why?.let { code ->
                        val tries = item.attempts.toInt()
                        val times = if (tries > 1) stringResource(R.string.run_tries, code, tries) else code
                        stringResource(R.string.details, times)
                    },
                ).joinToString("\n"),
        )
    }
    if (state.next != null) {
        item {
            TextButton(
                { model.more() },
                Modifier.padding(horizontal = 8.dp),
            ) { Text(stringResource(R.string.run_more)) }
        }
    }
}

/** Why a run that did not simply finish ended as it did, and what to do about it, here. */
@Composable
private fun Ending(
    run: RunRecord,
    /** What its sync's main button does now; `null` when there is no such sync. */
    start: SyncStart?,
    onStart: (SyncStart) -> Unit,
    onReview: () -> Unit,
) {
    val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)
    val again: @Composable () -> Unit = {
        if (start != null && start != SyncStart.Stop && start.isOffered) {
            Button({ if (start == SyncStart.Review) onReview() else onStart(start) }, wide) {
                Text(start.words(), textAlign = TextAlign.Center)
            }
        }
    }
    when {
        run.wasStopped -> {
            Note(stringResource(R.string.run_stopped_note))
        }

        run.result == RunResult.WAITING -> {
            Note(stringResource(waitingAdvice(run.detail)))
            if (waitsForTailscale(run.detail)) OpenTailscale()
            again()
        }

        run.result == RunResult.STOPPED_BY_GUARD -> {
            Note(stringResource(R.string.run_guard_note))
            if (start != null) Button(onReview, wide) { Text(stringResource(R.string.sync_review_changes)) }
        }

        run.result == RunResult.FAILED -> {
            run.errorCode?.let { ProblemRow(failure(it)) }
            Note(stringResource(R.string.run_kept_note))
            again()
        }
    }
}

@Composable
private fun Counts(
    run: RunRecord,
    names: SideNames,
) {
    val counts = run.counts
    val context = LocalContext.current

    @Composable
    fun line(
        count: ULong,
        @PluralsRes words: Int,
        size: ULong = 0u,
        vararg more: Any,
    ) {
        if (count == 0uL) return
        val said = pluralStringResource(words, count.toInt(), count.toInt(), *more)
        Note(if (size > 0u) stringResource(R.string.run_with_size, said, bytes(context, size)) else said)
    }
    line(counts.filesToTarget, R.plurals.run_copied, counts.bytesToTarget, names.other)
    line(counts.filesToHub, R.plurals.run_copied, counts.bytesToHub, names.first)
    line(counts.trashed, R.plurals.run_to_trash)
    line(counts.renamed, R.plurals.run_files_renamed)
    line(counts.conflicts, R.plurals.conflicts)
    line(counts.failed, R.plurals.run_files_failed)
    line(counts.skipped, R.plurals.run_items_skipped)
    val all =
        with(counts) { listOf(filesToTarget, filesToHub, trashed, renamed, conflicts, failed, skipped) }
    if (all.all { it == 0uL }) Note(stringResource(R.string.run_same))
}

@Composable
private fun placeName(
    places: PlacesState,
    sync: SyncOverview?,
    pairId: Long,
): String {
    val target = sync?.targets?.firstOrNull { it.pairId == pairId }
    return target?.let { places.name(it.locationId, stringResource(R.string.place_removed)) }
        ?: stringResource(R.string.run_place_gone)
}

/** The engine keeps a run that a person stopped as failed, with this code. */
private val RunRecord.wasStopped get() = result == RunResult.FAILED && errorCode == "cancelled"

private fun RunRecord.took(): Long? =
    endedMs?.minus(startedMs)?.takeIf { result == RunResult.DONE || result == RunResult.DONE_WITH_ISSUES }

private fun RunRecord.headline(
    context: Context,
    live: Boolean,
): String =
    context.getString(
        when {
            live || result == null -> R.string.status_syncing
            wasStopped -> R.string.status_stopped
            result == RunResult.WAITING -> waitingWords(detail)
            else -> result!!.words()
        },
    )

private fun RunRecord.icon(live: Boolean): Int =
    when {
        live || result == null -> R.drawable.ic_sync
        wasStopped -> R.drawable.ic_stop
        else -> result!!.icon()
    }

private fun RunResult.words(): Int =
    when (this) {
        RunResult.DONE -> R.string.done
        RunResult.DONE_WITH_ISSUES -> R.string.status_problems
        RunResult.WAITING -> R.string.waiting_other
        RunResult.STOPPED_BY_GUARD -> R.string.status_needs_approval
        RunResult.FAILED -> R.string.status_failed
    }

private fun RunResult.icon(): Int =
    when (this) {
        RunResult.DONE -> R.drawable.ic_check
        RunResult.DONE_WITH_ISSUES, RunResult.STOPPED_BY_GUARD -> R.drawable.ic_warning
        RunResult.WAITING -> R.drawable.ic_schedule
        RunResult.FAILED -> R.drawable.ic_error
    }

private fun RunTrigger.words(): Int =
    when (this) {
        RunTrigger.MANUAL -> R.string.by_hand
        RunTrigger.ON_OPEN -> R.string.by_open
        RunTrigger.ON_CHANGE -> R.string.by_change
        RunTrigger.SCHEDULED -> R.string.by_schedule
        RunTrigger.AUTOMATION -> R.string.by_other
    }

/** How it ended in one folder, and what it did there in numbers. */
private fun PairOutcome.words(
    context: Context,
    stopped: Boolean,
): String {
    val ended =
        when {
            result == RunResult.WAITING -> {
                waitingWords(detail)
            }

            result == RunResult.FAILED -> {
                if (stopped) R.string.status_stopped else R.string.run_unfinished
            }

            result == RunResult.DONE && done + failed + skipped + conflicts == 0uL -> {
                R.string.run_nothing
            }

            else -> {
                result.words()
            }
        }
    val numbers =
        listOf(done to R.string.run_done_count, failed to R.string.run_failed, skipped to R.string.run_skipped)
            .filter { it.first > 0u && result != RunResult.STOPPED_BY_GUARD }
            .map { (count, words) -> context.getString(words, count.toLong()) } +
            listOfNotNull(
                conflicts.toInt().takeIf { it > 0 }?.let {
                    context.resources.getQuantityString(R.plurals.conflicts, it, it)
                },
                issues.toInt().takeIf { it > 0 }?.let {
                    context.resources.getQuantityString(R.plurals.run_cannot_copy, it, it)
                },
            )
    return listOf(context.getString(ended), numbers.joinToString(", ")).filter { it.isNotEmpty() }.joinToString("\n")
}

private fun RunItemRecord.words(
    context: Context,
    names: SideNames,
): String {
    val act = action.words(context, side, names)
    val what = if (bytes > 0u) context.getString(R.string.run_with_size, act, bytes(context, bytes)) else act
    return when (state) {
        SyncItemState.FAILED -> context.getString(R.string.run_item_failed, what)
        SyncItemState.SKIPPED -> context.getString(R.string.run_item_skipped)
        SyncItemState.PLANNED, SyncItemState.RUNNING -> context.getString(R.string.run_item_undone, what)
        SyncItemState.DONE -> what
    }
}
