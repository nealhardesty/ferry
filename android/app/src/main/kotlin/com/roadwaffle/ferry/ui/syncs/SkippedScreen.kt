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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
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
import uniffi.ferry_ffi.ExclusionRecord
import uniffi.ferry_ffi.SkippedFolder

data class Skipped(
    val folders: List<SkippedFolder>,
    val exclusions: List<ExclusionRecord>,
)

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
                Skipped(
                    // One file in the first folder speaks for every other: one row.
                    ferry.core.skippedFolders(syncId).distinctBy { it.locationId to it.path },
                    ferry.core.exclusions(syncId),
                )
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val removed = stringResource(R.string.place_removed)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.skipped_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val skipped = state.value
        if (skipped == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (skipped.folders.isEmpty() && skipped.exclusions.isEmpty()) {
            EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.skipped_none),
                stringResource(R.string.skipped_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("skipped"), contentPadding = readable()) {
                if (skipped.folders.isNotEmpty()) {
                    item {
                        SectionTitle(R.string.skipped_folders)
                        Note(stringResource(R.string.skipped_folders_note))
                    }
                }
                items(skipped.folders, key = { "${it.locationId}/${it.path}" }) { folder ->
                    val place = places.name(folder.locationId, removed)
                    Row(
                        title = folder.path.ifEmpty { stringResource(R.string.skipped_everything) },
                        icon = R.drawable.ic_folder,
                        detail =
                            stringResource(
                                if (folder.isGone) R.string.skipped_gone else R.string.skipped_by,
                                place,
                            ),
                        trailing = {
                            Again(!state.working) {
                                model.act { ferry.core.unskipFolder(syncId, null, folder.path) }
                            }
                        },
                    )
                }
                if (skipped.exclusions.isNotEmpty()) {
                    item {
                        SectionTitle(R.string.skipped_remembered)
                        Note(stringResource(R.string.skipped_remembered_note))
                    }
                }
                items(skipped.exclusions, key = { it.id }) { item ->
                    Row(
                        title = item.path,
                        icon = if (item.isFolder) R.drawable.ic_folder else R.drawable.ic_draft,
                        trailing = { Again(!state.working) { model.act { ferry.core.include(item.id) } } },
                    )
                }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun Again(
    enabled: Boolean,
    onClick: () -> Unit,
) = TextButton(onClick, enabled = enabled) { Text(stringResource(R.string.skipped_again)) }
