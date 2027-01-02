package com.roadwaffle.ferry.ui.syncs

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.runtime.lockedVault
import com.roadwaffle.ferry.ui.SyncList
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.RunsWhen
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.line
import com.roadwaffle.ferry.words.nextRun
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncStanding
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** Every sync, how it is, and the one button that runs it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncsScreen(
    ferry: Ferry,
    onNew: () -> Unit,
    onOpen: (Long) -> Unit,
    onReview: (Long) -> Unit,
    onHistory: (Long) -> Unit,
    onList: (Long, SyncList) -> Unit,
    /** The conflicts or the problems of every sync. */
    onAll: (SyncList) -> Unit,
) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    // Read so that the rows follow a location's new name.
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val removed = stringResource(R.string.place_removed)
    val act = rememberSyncStarter(ferry)
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.nav_syncs)) },
                navigationIcon = { BarButtons(onBack = null) },
                actions = { SymbolButton(R.drawable.ic_add, R.string.syncs_new, onClick = onNew) },
            )
        },
    ) { padding ->
        if (!state.loaded || !places.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        if (state.syncs.isEmpty()) {
            return@Scaffold EmptyState(
                drawing = Drawing.CROSSING,
                icon = R.drawable.ic_sync,
                title = stringResource(R.string.syncs_none),
                detail = stringResource(R.string.syncs_none_advice),
                modifier = Modifier.padding(padding),
                action = stringResource(R.string.syncs_new),
                onAction = onNew,
                below = { HelpLink(HelpTopic.SYNC, words = R.string.help_sync) },
            )
        }
        LazyColumn(Modifier.padding(padding).testTag("syncs"), contentPadding = readable()) {
            item { Attention(state.syncs, onAll) }
            items(state.syncs, key = { it.sync.id }) { sync ->
                val id = sync.sync.id
                val status = state.status(sync)
                val live = state.live[id]
                val start = SyncStart.of(sync, state, places)
                var menu by remember { mutableStateOf(false) }
                Column {
                    ListRow(
                        title = sync.sync.settings.name,
                        icon = status.icon(),
                        tint = status.color(),
                        detail =
                            listOfNotNull(
                                foldersLine(sync, ferry.syncs.names(sync, removed)),
                                status.line(
                                    context,
                                    sync,
                                    state.standings[id],
                                    places.lockedVault(sync)?.vault?.name,
                                ),
                                runsLine(sync, state.standings[id], live != null),
                                attentionLine(sync),
                            ).joinToString("\n"),
                        onClick = { onOpen(id) },
                        onLongClick = { menu = true },
                        trailing = {
                            Box {
                                SyncMenu(ferry, sync, menu, { menu = false }, { onReview(id) }, { onHistory(id) }) {
                                    onList(id, it)
                                }
                            }
                            if (start != SyncStart.TurnOn && start != SyncStart.Review && start.isOffered) {
                                IconButton({ act(sync, start) }) { Symbol(start.icon, description = start.words()) }
                            }
                        },
                    )
                    if (live != null) {
                        LiveProgress(live, Modifier.padding(start = 56.dp, end = 16.dp, bottom = 8.dp), lines = 2)
                    }
                }
            }
        }
    }
}

/** "Syncs in background · Next run at 02:00": a sync that is off has no next one. */
@Composable
internal fun runsLine(
    sync: SyncOverview,
    standing: SyncStanding?,
    running: Boolean,
): String? {
    if (!sync.sync.settings.enabled) return null
    val next = nextRun(LocalContext.current, standing?.nextRunMs).takeIf { !running }
    return listOfNotNull(stringResource(RunsWhen.of(sync, standing).words), next).joinToString(" · ")
}

@Composable
private fun attentionLine(sync: SyncOverview): String? {
    val conflicts = sync.openConflicts.toInt()
    val problems = sync.issues.toInt()
    return listOfNotNull(
        if (conflicts > 0) pluralStringResource(R.plurals.conflicts, conflicts, conflicts) else null,
        if (problems > 0) pluralStringResource(R.plurals.problems, problems, problems) else null,
    ).joinToString(" · ").ifEmpty { null }
}

/** What waits for a person in any sync, before the syncs themselves. */
@Composable
private fun Attention(
    syncs: List<SyncOverview>,
    onAll: (SyncList) -> Unit,
) = Column {
    val conflicts = syncs.sumOf { it.openConflicts }.toInt()
    val problems = syncs.sumOf { it.issues }.toInt()
    if (conflicts > 0) {
        ListRow(
            title = pluralStringResource(R.plurals.conflicts_to_resolve, conflicts, conflicts),
            icon = R.drawable.ic_warning,
            tint = MaterialTheme.colorScheme.tertiary,
            detail = stringResource(R.string.conflicts_safe),
            onClick = { onAll(SyncList.CONFLICTS) },
        )
    }
    if (problems > 0) {
        ListRow(
            title = pluralStringResource(R.plurals.problems_all, problems, problems),
            icon = R.drawable.ic_error,
            tint = MaterialTheme.colorScheme.error,
            detail = stringResource(R.string.problems_all_line),
            onClick = { onAll(SyncList.PROBLEMS) },
        )
    }
}

/** "Photos ↔ NAS", with an arrow one way when files go one way. */
@Composable
fun foldersLine(
    sync: SyncOverview,
    names: SideNames,
): String {
    val more = sync.targets.size - 1
    val other = if (more > 0) stringResource(R.string.sync_and_more, names.other, more) else names.other
    val shape = if (sync.sync.settings.mode == SyncMode.TWO_WAY) R.string.sync_from_to else R.string.sync_mirror_to
    return stringResource(shape, names.first, other)
}

/** How far a run is: a bar that never goes back, or one that only says it is working. */
@Composable
fun RunBar(
    run: LiveRun,
    modifier: Modifier = Modifier,
) {
    val fraction = run.fraction
    if (fraction == null) {
        LinearProgressIndicator(modifier.fillMaxWidth())
    } else {
        LinearProgressIndicator({ fraction }, modifier.fillMaxWidth())
    }
}

@DrawableRes
fun SyncStatus.icon(): Int =
    when (this) {
        SyncStatus.Off -> R.drawable.ic_pause
        is SyncStatus.Moving -> if (isStuck) R.drawable.ic_warning else R.drawable.ic_schedule
        SyncStatus.Syncing -> R.drawable.ic_sync
        SyncStatus.NeedsApproval, SyncStatus.Problems -> R.drawable.ic_warning
        is SyncStatus.Waiting, is SyncStatus.Overdue, SyncStatus.Due, SyncStatus.NotRunYet -> R.drawable.ic_schedule
        is SyncStatus.Failed -> R.drawable.ic_error
        SyncStatus.Stopped -> R.drawable.ic_stop
        SyncStatus.UpToDate -> R.drawable.ic_check
    }

/** Colour only where somebody has to look; waiting is no fault. */
@Composable
fun SyncStatus.color(): Color =
    when (this) {
        SyncStatus.Syncing, SyncStatus.UpToDate -> MaterialTheme.colorScheme.primary
        SyncStatus.NeedsApproval, SyncStatus.Problems -> MaterialTheme.colorScheme.tertiary
        is SyncStatus.Failed -> MaterialTheme.colorScheme.error
        SyncStatus.Moving(isStuck = true) -> MaterialTheme.colorScheme.tertiary
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
