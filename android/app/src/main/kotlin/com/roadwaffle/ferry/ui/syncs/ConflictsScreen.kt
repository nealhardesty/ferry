package com.roadwaffle.ferry.ui.syncs

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.unit.dp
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
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.time
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictKind
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.ConflictVersion
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncMode

/** The files a sync could not decide about: both versions side by side, and one tap for each answer (SPEC §6.7). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConflictsScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
    onFolder: (Long, String) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                ferry.core.conflicts(syncId, openOnly = true, after = null, limit = SHOWN).conflicts
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val removed = stringResource(R.string.place_removed)
    val sync = syncs.sync(syncId)?.sync?.settings
    // Asked about before a version goes that no trash will hold (SPEC §6.7).
    var asking by remember { mutableStateOf<Pair<ConflictRecord, ConflictChoice>?>(null) }
    val resolve = { id: Long, choice: ConflictChoice -> model.act { ferry.core.resolveConflict(id, choice) } }
    asking?.let { (conflict, choice) ->
        ConfirmDialog(
            title = stringResource(R.string.conflict_delete_title, lastName(conflict.path)),
            body = stringResource(R.string.conflict_delete_body),
            confirm = stringResource(R.string.conflict_delete),
            destructive = true,
            onDismiss = { asking = null },
        ) { resolve(conflict.id, choice) }
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.conflicts_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val conflicts = state.value
        if (conflicts == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (conflicts.isEmpty()) {
            EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.conflicts_none),
                stringResource(R.string.conflicts_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("conflicts"), contentPadding = readable()) {
                items(conflicts, key = { it.id }) { conflict ->
                    val names =
                        SideNames(
                            first = places.name(conflict.hubLocationId, removed),
                            other = places.name(conflict.targetLocationId, removed),
                        )
                    ConflictCard(conflict, names, !state.working && !conflict.skippingUnreadable, onFolder) { choice ->
                        if (choice.deletesForGood(sync)) asking = conflict to choice else resolve(conflict.id, choice)
                    }
                }
                item {
                    val days = sync?.trashDays?.toInt() ?: 0
                    Note(
                        when {
                            sync == null -> ""
                            !sync.useTrash -> stringResource(R.string.conflict_no_trash)
                            else -> pluralStringResource(R.plurals.conflict_trash, days, days)
                        },
                    )
                    if (sync != null && sync.mode != SyncMode.TWO_WAY) {
                        Note(stringResource(R.string.conflict_one_way))
                    }
                    HelpLink(HelpTopic.CONFLICTS)
                }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

/** Whether this answer deletes a version that nothing keeps. Asked too when the sync's settings are not known. */
internal fun ConflictChoice.deletesForGood(sync: SyncDraft?): Boolean =
    this != ConflictChoice.KEEP_BOTH && sync?.useTrash != true

@Composable
private fun ConflictCard(
    conflict: ConflictRecord,
    names: SideNames,
    enabled: Boolean,
    onFolder: (Long, String) -> Unit,
    onChoose: (ConflictChoice) -> Unit,
) = Column(Modifier.padding(vertical = 8.dp)) {
    val folder = conflict.path.substringBeforeLast('/', "")
    Row(
        title = conflict.path,
        icon = R.drawable.ic_warning,
        detail = stringResource(conflict.kind.words()),
    )
    Version(names.first, conflict.hub) { onFolder(conflict.hubLocationId, folder) }
    Version(names.other, conflict.target) { onFolder(conflict.targetLocationId, folder) }
    if (conflict.skippingUnreadable) Note(stringResource(R.string.waiting_skipping))
    // A folder is never replaced by a file, or the other way: only both can stay.
    if (!conflict.isFolder) {
        Choice(stringResource(R.string.conflict_keep, names.first), enabled) { onChoose(ConflictChoice.KEEP_HUB) }
        Choice(stringResource(R.string.conflict_keep, names.other), enabled) { onChoose(ConflictChoice.KEEP_TARGET) }
    }
    Choice(stringResource(R.string.conflict_both), enabled) { onChoose(ConflictChoice.KEEP_BOTH) }
    HorizontalDivider()
}

@Composable
private fun Choice(
    words: String,
    enabled: Boolean,
    onClick: () -> Unit,
) = TextButton(onClick, Modifier.padding(horizontal = 8.dp), enabled) { Text(words) }

@Composable
private fun Version(
    place: String,
    version: ConflictVersion,
    onFolder: () -> Unit,
) {
    val context = LocalContext.current
    val size = version.size
    Row(
        title = place,
        icon = R.drawable.ic_draft,
        detail =
            if (size == null) {
                stringResource(R.string.conflict_no_file)
            } else {
                listOfNotNull(
                    if (size == 0uL) stringResource(R.string.conflict_empty) else bytes(context, size),
                    version.modifiedMs?.let { "${date(context, it)}, ${time(context, it)}" },
                ).joinToString(" · ")
            },
        onClick = onFolder,
    )
}

@StringRes
private fun ConflictKind.words(): Int =
    when (this) {
        ConflictKind.BOTH_CHANGED -> R.string.conflict_both_changed
        ConflictKind.UNKNOWN_IN_MIRROR -> R.string.conflict_unknown
        ConflictKind.EMPTY_REPLACEMENT -> R.string.conflict_emptied
        ConflictKind.TYPE_CHANGED -> R.string.conflict_type
    }

private const val SHOWN = 500u
