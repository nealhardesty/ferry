package com.roadwaffle.ferry.ui.wide

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.SyncRoute
import com.roadwaffle.ferry.ui.SyncsRoute
import com.roadwaffle.ferry.ui.common.LittleFerry
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.syncs.RunBar
import com.roadwaffle.ferry.ui.syncs.TurnOffButton
import com.roadwaffle.ferry.ui.syncs.mayStartAgain
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.waitingWords
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncOverview

/** How a run ended, for the few seconds after it did. */
data class Ending(
    val syncId: Long,
    val name: String,
    val kind: Kind,
    /** How many files a run copied, removed or renamed. */
    val files: Int = 0,
    val detail: String? = null,
) {
    enum class Kind { SYNCED, NOTHING, WAITING, STOPPED, PROBLEMS }

    /** It asks for somebody: it stays until it is seen. */
    val stays: Boolean get() = kind == Kind.PROBLEMS

    /** Whether it is still true: what was wrong may have been settled since, or the sync removed. */
    fun holds(state: SyncsState): Boolean {
        if (!stays) return true
        val sync = state.sync(syncId) ?: return false
        return state.status(sync).let { it is SyncStatus.Problems || it is SyncStatus.Failed }
    }

    fun words(context: Context): String =
        when (kind) {
            Kind.SYNCED -> context.resources.getQuantityString(R.plurals.strip_synced, files, name, files)
            Kind.NOTHING -> context.getString(R.string.strip_nothing, name)
            Kind.WAITING -> context.getString(R.string.strip_ended, name, context.getString(waitingWords(detail)))
            Kind.STOPPED -> context.getString(R.string.strip_stopped, name)
            Kind.PROBLEMS -> context.getString(R.string.strip_problems, name)
        }

    companion object {
        /** `null` where something else says it already: a run that needs approval has a line of its own. */
        fun of(
            syncId: Long,
            name: String,
            result: RunResult,
            counts: RunCounts,
            run: RunRecord?,
        ): Ending? {
            val files = (counts.filesToTarget + counts.filesToHub + counts.trashed + counts.renamed).toInt()
            return when (result) {
                RunResult.DONE -> {
                    Ending(syncId, name, if (files == 0) Kind.NOTHING else Kind.SYNCED, files)
                }

                RunResult.WAITING -> {
                    Ending(syncId, name, Kind.WAITING, detail = run?.detail)
                }

                RunResult.STOPPED_BY_GUARD -> {
                    null
                }

                RunResult.DONE_WITH_ISSUES, RunResult.FAILED -> {
                    Ending(syncId, name, if (run?.errorCode == "cancelled") Kind.STOPPED else Kind.PROBLEMS)
                }
            }
        }
    }
}

/** Hears how runs end while Ferry is looked at. */
class StripModel(
    private val ferry: Ferry,
) : ViewModel() {
    private val mutableEnding = MutableStateFlow<Ending?>(null)
    val ending: StateFlow<Ending?> = mutableEnding.asStateFlow()
    private var fading: Job? = null
    private val mutableLooked = MutableStateFlow(emptySet<Long>())

    /** The syncs that wait for approval and whose line in a folder was tapped: it is not said there again. */
    val looked: StateFlow<Set<Long>> = mutableLooked.asStateFlow()

    /** Whether the strip is there. Known here and not in a screen, so that going to another folder changes nothing. */
    val shown = steady(flowOf(emptySet()))
    val shownInFolder = steady(mutableLooked)

    private fun steady(looked: Flow<Set<Long>>): StateFlow<Boolean> =
        combine(ferry.syncs.state, mutableEnding, looked, ::said)
            .steadied()
            .stateIn(viewModelScope, SharingStarted.Eagerly, false)

    init {
        viewModelScope.launch { ferry.events.collect(::hear) }
    }

    private suspend fun hear(event: Event) {
        when (event) {
            is Event.SyncRunStarted -> {
                if (mutableEnding.value?.syncId == event.syncId) seen()
                mutableLooked.update { it - event.syncId }
            }

            is Event.SyncRunFinished -> {
                ended(event)
            }

            else -> {}
        }
    }

    private suspend fun ended(event: Event.SyncRunFinished) =
        quietly {
            val sync = ferry.core.syncs().firstOrNull { it.sync.id == event.syncId } ?: return@quietly
            val ending =
                Ending.of(event.syncId, sync.sync.settings.name, event.result, event.counts, sync.lastRun)
                    ?: return@quietly
            // Nobody asked for it, nobody saw it run, and nothing came of it.
            val silent = ending.kind == Ending.Kind.NOTHING && sync.lastRun?.trigger != RunTrigger.MANUAL
            if (silent && !shown.value) return@quietly
            val before = mutableEnding.value
            // One that stays is not pushed out by one that does not.
            if (before != null && before.stays && !ending.stays && before.syncId != ending.syncId) return@quietly
            fading?.cancel()
            mutableEnding.value = ending
            if (!ending.stays) {
                fading =
                    viewModelScope.launch {
                        delay(if (ferry.syncs.stopped.mayStartAgain(sync)) OFFERED_MS else SHOWN_MS)
                        mutableEnding.value = null
                    }
            }
        }

    fun lookedAt(syncId: Long) = mutableLooked.update { it + syncId }

    fun seen() {
        fading?.cancel()
        mutableEnding.value = null
    }

    private companion object {
        const val SHOWN_MS = 3000L

        /** With Turn Off in it, which takes a moment to read and to reach. */
        const val OFFERED_MS = 10_000L
    }
}

enum class StripStyle {
    /** Across the foot of the sidebar, or over a phone's tabs. */
    FOOT,

    /** At the foot of a folder on a phone, where there are no tabs. */
    FOLDER,

    /** In the corner, while the sidebar is closed. */
    PILL,
}

private data class Line(
    val syncId: Long?,
    val words: String,
    @param:DrawableRes val icon: Int,
    val run: LiveRun? = null,
    /** The one run there is, which can be stopped from here. */
    val stops: Boolean = false,
    val ending: Boolean = false,
)

/** The first sync that waits for the person, but for those they have [looked] at. */
private fun SyncsState.asking(looked: Set<Long>): SyncOverview? =
    syncs.firstOrNull { it.sync.id !in looked && status(it) == SyncStatus.NeedsApproval }

internal fun said(
    state: SyncsState,
    ending: Ending?,
    looked: Set<Long>,
): Said =
    when {
        state.live.isNotEmpty() -> Said.RUNNING
        ending?.holds(state) == true || state.asking(looked) != null -> Said.NEWS
        else -> Said.NOTHING
    }

@Composable
private fun line(
    state: SyncsState,
    ending: Ending?,
    looked: Set<Long>,
): Line? {
    val context = LocalContext.current
    val running = state.live.entries.firstOrNull()
    val waiting = state.asking(looked)
    return when {
        running != null && state.live.size > 1 -> {
            Line(null, stringResource(R.string.strip_many, state.live.size), R.drawable.ic_sync, together(state))
        }

        running != null -> {
            val run = running.value
            val name =
                state
                    .sync(running.key)
                    ?.sync
                    ?.settings
                    ?.name
                    .orEmpty()
            Line(
                running.key,
                if (run.total > 0u) {
                    stringResource(R.string.strip_counted, name, run.done.toLong(), run.total.toLong())
                } else {
                    stringResource(R.string.strip_syncing, name)
                },
                R.drawable.ic_sync,
                run,
                stops = true,
            )
        }

        ending != null && ending.holds(state) -> {
            val icon =
                when (ending.kind) {
                    Ending.Kind.SYNCED, Ending.Kind.NOTHING -> R.drawable.ic_check
                    Ending.Kind.WAITING -> R.drawable.ic_schedule
                    Ending.Kind.STOPPED -> R.drawable.ic_stop
                    Ending.Kind.PROBLEMS -> R.drawable.ic_warning
                }
            Line(ending.syncId, ending.words(context), icon, ending = true)
        }

        waiting != null -> {
            Line(
                waiting.sync.id,
                stringResource(R.string.strip_needs, waiting.sync.settings.name),
                R.drawable.ic_warning,
            )
        }

        else -> {
            null
        }
    }
}

/** What several runs have done between them. */
internal fun together(state: SyncsState): LiveRun {
    val runs = state.live.values
    val known = runs.mapNotNull { it.fraction }
    return LiveRun(
        runId = 0,
        fraction = if (known.size == runs.size && known.isNotEmpty()) known.average().toFloat() else null,
    )
}

/** One line at the foot of the window: what is syncing, and for a moment how it ended (SPEC §16.1). */
@Composable
fun StatusStrip(
    ferry: Ferry,
    style: StripStyle,
    modifier: Modifier = Modifier,
) {
    val shell = LocalShell.current
    val model = viewModel { StripModel(ferry) }
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    val ending by model.ending.collectAsStateWithLifecycle()
    val looked by model.looked.collectAsStateWithLifecycle()
    val inFolder = style == StripStyle.FOLDER
    val now = line(state, ending, if (inFolder) looked else emptySet())
    val there by (if (inFolder) model.shownInFolder else model.shown).collectAsStateWithLifecycle()
    // Kept while it leaves the screen, and until the next thing there is to say.
    var shown by remember { mutableStateOf(now) }
    if (now != null) shown = now
    var lists by rememberSaveable { mutableStateOf(false) }
    val open: (Line) -> Unit = { line ->
        val id = line.syncId
        if (line.ending) model.seen()
        if (id != null && line.run == null) model.lookedAt(id)
        when {
            id == null -> lists = true
            shell.plan.wide -> shell.show(Place.Sync(id))
            else -> shell.place.navigate(SyncRoute(id))
        }
    }
    if (lists) {
        RunningSyncs(ferry, { lists = false }) {
            if (shell.plan.wide) {
                shell.show(
                    Place.Syncs,
                )
            } else {
                shell.place.navigate(SyncsRoute) { launchSingleTop = true }
            }
        }
    }
    AnimatedVisibility(there, modifier, fadeIn() + expandVertically(), fadeOut() + shrinkVertically()) {
        val line = shown ?: return@AnimatedVisibility
        val colors = MaterialTheme.colorScheme
        Surface(
            onClick = { open(line) },
            modifier =
                (
                    if (style ==
                        StripStyle.PILL
                    ) {
                        Modifier.padding(12.dp).widthIn(max = 400.dp)
                    } else {
                        Modifier.fillMaxWidth()
                    }
                ).testTag("strip"),
            shape = if (style == StripStyle.PILL) CircleShape else RectangleShape,
            color = colors.secondaryContainer,
            shadowElevation = if (style == StripStyle.PILL) 3.dp else 0.dp,
        ) {
            Column {
                Row(
                    Modifier.heightIn(min = 48.dp).padding(start = 16.dp, end = if (line.stops) 4.dp else 16.dp),
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    line.run?.let { LittleFerry(it.fraction, MaterialTheme.colorScheme.primary) } ?: Symbol(line.icon)
                    Text(
                        line.words,
                        Modifier
                            .weight(1f, fill = style != StripStyle.PILL)
                            .padding(vertical = 8.dp),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    val id = line.syncId
                    if (line.stops && id != null) {
                        SymbolButton(R.drawable.ic_stop, R.string.stop) { ferry.syncs.stop(id) }
                    }
                    val stopped = state.sync(id ?: 0).takeIf { line.ending }
                    if (stopped != null && mayStartAgain(ferry, stopped)) {
                        TurnOffButton(ferry, stopped, onDone = model::seen)
                    }
                }
                line.run?.let {
                    RunBar(it, Modifier.padding(horizontal = if (style == StripStyle.PILL) 24.dp else 0.dp))
                }
            }
        }
    }
}
