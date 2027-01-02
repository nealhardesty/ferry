package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Carried
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SkipItem
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncSide

/** What a sync leaves alone, and the way back (SPEC §6.14, §6.15). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SkippedScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                NotSynced.of(ferry.core.skippedFolders(syncId), ferry.core.exclusions(syncId))
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val skips by ferry.skips.state.collectAsStateWithLifecycle()
    // Undone, or removed, in the question over this screen.
    LaunchedEffect(skips.changes) { model.act {} }
    val sync = syncs.sync(syncId)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.skipped_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val rows = state.value
        if (rows == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
            return@Scaffold
        }
        if (rows.isEmpty()) {
            return@Scaffold EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.skipped_none),
                stringResource(R.string.skipped_none_body),
                Modifier.padding(padding),
            )
        }

        @Composable
        fun Entry(row: NotSynced) =
            NotSyncedRow(
                row,
                places,
                sync,
                working = state.working,
                onRemove =
                    sync?.copiesOf(row)?.let { { ferry.skips.ask(it, leavesOut = false) } },
            ) {
                model.act {
                    when (row) {
                        is NotSynced.ByFile -> ferry.skips.again(syncId, row.pairId, row.path)
                        is NotSynced.ByFerry -> ferry.core.include(row.record.id)
                    }
                }
            }
        LazyColumn(Modifier.padding(padding).testTag("skipped"), contentPadding = readable()) {
            val (byFile, byFerry) = rows.partition { it is NotSynced.ByFile }
            if (byFile.isNotEmpty()) {
                item {
                    SectionTitle(R.string.skipped_folders)
                    Note(stringResource(R.string.skipped_folders_note))
                }
            }
            items(byFile, key = { it.key }) { Entry(it) }
            if (byFerry.isNotEmpty()) {
                item {
                    SectionTitle(R.string.skipped_remembered)
                    Note(stringResource(R.string.skipped_remembered_note))
                }
            }
            items(byFerry, key = { it.key }) { Entry(it) }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

/** The row as something whose copies can be removed, seen from the first folder that has the original. */
private fun SyncOverview.copiesOf(row: NotSynced): SkipItem? {
    if (!row.mayHaveCopies) return null
    return SkipItem(
        sync.settings.hubLocationId,
        row.path,
        isFolder = true,
        listOf(Carried(this, row.pairId, row.path)),
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun NotSyncedRow(
    row: NotSynced,
    places: PlacesState,
    sync: SyncOverview?,
    working: Boolean,
    onRemove: (() -> Unit)?,
    onAgain: () -> Unit,
) = Column {
    Row(
        title = row.path.ifEmpty { stringResource(R.string.skipped_everything) },
        icon = if (row.isFolder) R.drawable.ic_folder else R.drawable.ic_draft,
        detail = row.words(places, sync),
        lines = 3,
    )
    FlowRow(Modifier.padding(start = 44.dp)) {
        TextButton(onAgain, enabled = !working) { Text(stringResource(R.string.skipped_again)) }
        if (onRemove != null) {
            TextButton(onRemove, enabled = !working) { Text(stringResource(R.string.skip_remove_copies)) }
        }
    }
}

/** Which side it is left out of, and what became of the copies. */
@Composable
private fun NotSynced.words(
    places: PlacesState,
    sync: SyncOverview?,
): String {
    val removed = stringResource(R.string.place_removed)
    return when (this) {
        is NotSynced.ByFile -> {
            val words =
                when {
                    folder.isGone -> R.string.skipped_gone
                    folder.side == SyncSide.HUB -> R.string.not_synced_first
                    else -> R.string.not_synced_there
                }
            stringResource(words, places.name(folder.locationId, removed))
        }

        is NotSynced.ByFerry -> {
            val target = sync?.targets?.firstOrNull { it.pairId == record.pairId }
            val where =
                target?.let { stringResource(R.string.not_synced_by, places.name(it.locationId, removed)) }
                    ?: stringResource(R.string.not_synced_anywhere)
            val copies = if (record.keptCopies) R.string.not_synced_kept else R.string.not_synced_removed
            where + " · " + stringResource(copies)
        }
    }
}
