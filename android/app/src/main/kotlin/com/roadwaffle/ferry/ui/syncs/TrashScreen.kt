package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SyncSide
import uniffi.ferry_ffi.TrashRecord

private data class TrashItem(
    val locationId: Long,
    val entry: TrashRecord,
)

/** What a sync's runs took away, with the way back (SPEC §6.8). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                val sync = ferry.core.sync(syncId)
                sync.targets
                    .flatMap { target ->
                        ferry.core.syncTrash(target.pairId, null, SHOWN).entries.map { entry ->
                            val hub = entry.side == SyncSide.HUB
                            TrashItem(if (hub) sync.sync.settings.hubLocationId else target.locationId, entry)
                        }
                    }.sortedByDescending { it.entry.trashedMs }
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val removed = stringResource(R.string.place_removed)
    var empties by remember { mutableStateOf(false) }
    val items = state.value
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.trash_title)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                if (!items.isNullOrEmpty()) {
                    TextButton({ empties = true }, enabled = !state.working) {
                        Text(stringResource(R.string.trash_empty_action))
                    }
                }
            },
        )
    }) { padding ->
        if (items == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (items.isEmpty()) {
            EmptyState(
                R.drawable.ic_delete,
                stringResource(R.string.trash_none),
                stringResource(R.string.trash_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("trash"), contentPadding = readable()) {
                item { Note(stringResource(R.string.trash_note)) }
                items(items, key = { "${it.entry.pairId}-${it.entry.id}" }) { item ->
                    val entry = item.entry
                    Row(
                        title = entry.originalPath,
                        icon = if (entry.isFolder) R.drawable.ic_folder else R.drawable.ic_draft,
                        detail =
                            listOfNotNull(
                                places.name(item.locationId, removed),
                                entry.size?.takeIf { !entry.isFolder }?.let { bytes(context, it) },
                                stringResource(R.string.trash_removed, ago(context, entry.trashedMs)),
                                stringResource(R.string.trash_until, date(context, entry.expiresMs)),
                            ).joinToString(" · "),
                        trailing = {
                            TextButton(
                                { model.act { ferry.core.restoreTrash(entry.pairId, entry.id) } },
                                enabled = !state.working,
                            ) { Text(stringResource(R.string.trash_put_back)) }
                        },
                    )
                }
            }
        }
    }
    if (empties) {
        val count = items.orEmpty().size
        ConfirmDialog(
            title = stringResource(R.string.trash_empty_title),
            body = pluralStringResource(R.plurals.trash_empty_body, count, count),
            confirm = stringResource(R.string.trash_empty_confirm),
            destructive = true,
            onDismiss = { empties = false },
        ) { model.act { ferry.core.emptySyncTrash(syncId) } }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

private const val SHOWN = 500u
