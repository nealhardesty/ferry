package com.roadwaffle.ferry.ui.syncs

import android.widget.Toast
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
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Heading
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
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.Event
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** What a sync's runs took away, place by place and day by day, with the way back (SPEC §6.8). */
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
                SyncTrash.read(ferry.core, syncId)
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val resources = LocalResources.current
    val removed = stringResource(R.string.place_removed)
    val skipping = syncs.sync(syncId)?.skippingUnreadable == true
    var empties by remember { mutableStateOf(false) }
    val trash = state.value
    val say = { words: String -> Toast.makeText(context, words, Toast.LENGTH_LONG).show() }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.trash_title)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                if (!trash?.days.isNullOrEmpty()) {
                    // Nothing is deleted while a vault is open without what it cannot read (SPEC §10.4).
                    TextButton({ empties = true }, enabled = !state.working && !skipping) {
                        Text(stringResource(R.string.trash_empty_action))
                    }
                }
            },
        )
    }) { padding ->
        if (trash == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (trash.days.isEmpty()) {
            EmptyState(
                R.drawable.ic_delete,
                stringResource(R.string.trash_none),
                stringResource(R.string.trash_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("trash"), contentPadding = readable()) {
                item {
                    val count = trash.summary.entries.toInt()
                    Row(
                        title = pluralStringResource(R.plurals.trash_count, count, count),
                        icon = R.drawable.ic_delete,
                        detail = bytes(context, trash.summary.bytes),
                    )
                    if (skipping) Note(stringResource(R.string.trash_skipping))
                    Note(stringResource(R.string.trash_note))
                }
                trash.days.forEach { day ->
                    val place = places.name(day.locationId, removed)
                    item {
                        val date = day.day.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG))
                        Heading("$place · $date · ${bytes(context, day.bytes)}")
                    }
                    items(day.items, key = { "${it.entry.pairId}-${it.entry.id}" }) { item ->
                        TrashRow(item, place, !state.working) {
                            model.act { ferry.core.restoreTrash(item.entry.pairId, item.entry.id) }
                        }
                    }
                    if (day.items.size > 1) {
                        item {
                            TextButton(
                                {
                                    model.act {
                                        val (back, stayed) = SyncTrash.putBack(ferry.core, day)
                                        val words =
                                            if (stayed == 0) R.plurals.trash_back_done else R.plurals.trash_back_some
                                        say(resources.getQuantityString(words, back, back, stayed))
                                    }
                                },
                                Modifier.padding(horizontal = 8.dp),
                                enabled = !state.working,
                            ) {
                                Text(pluralStringResource(R.plurals.trash_back_all, day.items.size, day.items.size))
                            }
                        }
                    }
                }
            }
        }
    }
    if (empties && trash != null) {
        val count = trash.summary.entries.toInt()
        ConfirmDialog(
            title = stringResource(R.string.trash_empty_title),
            body =
                pluralStringResource(R.plurals.trash_empty_all, count, count, bytes(context, trash.summary.bytes)),
            confirm = stringResource(R.string.trash_empty_confirm),
            destructive = true,
            onDismiss = { empties = false },
        ) { model.act { ferry.core.emptySyncTrash(syncId) } }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun TrashRow(
    item: TrashItem,
    place: String,
    enabled: Boolean,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val entry = item.entry
    val spoken = stringResource(R.string.trash_back_of, lastName(entry.originalPath))
    Row(
        title = entry.originalPath,
        icon = if (entry.isFolder) R.drawable.ic_folder else R.drawable.ic_draft,
        detail =
            listOfNotNull(
                entry.size?.takeIf { !entry.isFolder }?.let { bytes(context, it) },
                stringResource(R.string.trash_in, place),
                stringResource(R.string.trash_removed, ago(context, entry.trashedMs)),
                stringResource(R.string.trash_until, date(context, entry.expiresMs)),
            ).joinToString(" · "),
        trailing = {
            TextButton(onBack, Modifier.semantics { contentDescription = spoken }, enabled) {
                Text(stringResource(R.string.trash_put_back))
            }
        },
    )
}
