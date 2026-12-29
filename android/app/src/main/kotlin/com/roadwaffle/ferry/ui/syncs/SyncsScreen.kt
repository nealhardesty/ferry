package com.roadwaffle.ferry.ui.syncs

import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncOverview
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** Every sync, how it is, and the one button that runs it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncsScreen(
    ferry: Ferry,
    onNew: () -> Unit,
    onOpen: (Long) -> Unit,
) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    // Read so that the rows follow a location's new name.
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val removed = stringResource(R.string.place_removed)
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.nav_syncs)) },
                actions = { SymbolButton(R.drawable.ic_add, R.string.syncs_new, onClick = onNew) },
            )
        },
    ) { padding ->
        if (!state.loaded || !places.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        if (state.syncs.isEmpty()) {
            return@Scaffold EmptyState(
                icon = R.drawable.ic_sync,
                title = stringResource(R.string.syncs_none),
                detail = stringResource(R.string.syncs_none_advice),
                modifier = Modifier.padding(padding),
                action = stringResource(R.string.syncs_new),
                onAction = onNew,
            )
        }
        LazyColumn(Modifier.padding(padding).testTag("syncs")) {
            items(state.syncs, key = { it.sync.id }) { sync ->
                val id = sync.sync.id
                val status = state.status(sync)
                val live = state.live[id]
                val title = stringResource(status.title())
                val finished =
                    sync.lastRun
                        ?.endedMs
                        ?.takeIf { status == SyncStatus.UpToDate }
                        ?.let { ago(context, it) }
                Column {
                    ListRow(
                        title = sync.sync.settings.name,
                        icon = status.icon(),
                        tint = status.color(),
                        detail =
                            foldersLine(sync, ferry.syncs.names(sync, removed)) + "\n" +
                                if (finished == null) title else stringResource(R.string.sync_ago, title, finished),
                        onClick = { onOpen(id) },
                        trailing = {
                            if (live != null) {
                                SymbolButton(R.drawable.ic_stop, R.string.stop) { ferry.syncs.stop(id) }
                            } else if (status != SyncStatus.Off && status != SyncStatus.NeedsApproval) {
                                SymbolButton(R.drawable.ic_sync, R.string.sync_now) { ferry.syncs.run(id) }
                            }
                        },
                    )
                    if (live != null) RunBar(live, Modifier.padding(start = 56.dp, end = 16.dp, bottom = 8.dp))
                }
            }
        }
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
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }

/** One line over the tabs while something runs, or when a sync waits for an answer. */
@Composable
fun SyncStrip(
    ferry: Ferry,
    onOpen: (Long) -> Unit,
) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    val running = state.live.entries.firstOrNull()
    val waiting = state.syncs.firstOrNull { state.status(it) == SyncStatus.NeedsApproval }
    val (id, words) =
        when {
            running != null && state.live.size > 1 -> {
                running.key to
                    stringResource(R.string.strip_many, state.live.size)
            }

            running != null -> {
                running.key to
                    stringResource(
                        R.string.strip_syncing,
                        state
                            .sync(running.key)
                            ?.sync
                            ?.settings
                            ?.name
                            .orEmpty(),
                    )
            }

            waiting != null -> {
                waiting.sync.id to stringResource(R.string.strip_needs, waiting.sync.settings.name)
            }

            else -> {
                return
            }
        }
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        modifier = Modifier.fillMaxWidth().clickable { onOpen(id) }.testTag("strip"),
    ) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(if (running != null) R.drawable.ic_sync else R.drawable.ic_warning)
                Text(words, style = MaterialTheme.typography.bodyMedium)
            }
            if (running != null) RunBar(running.value)
        }
    }
}
