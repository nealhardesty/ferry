package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.runtime.lockedVault
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.runtime.vaultToOpen
import com.roadwaffle.ferry.ui.SyncList
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.TrashSummary

/** All that can be done to a sync, from wherever its row is: the list, the sidebar. */
@Composable
fun SyncMenu(
    ferry: Ferry,
    sync: SyncOverview,
    shown: Boolean,
    onDismiss: () -> Unit,
    onReview: () -> Unit,
    onHistory: () -> Unit,
    onList: (SyncList) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val act = rememberSyncStarter(ferry)
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val id = sync.sync.id
    val enabled = sync.sync.settings.enabled
    var renames by remember { mutableStateOf(false) }
    var removes by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }

    fun attempt(work: suspend () -> Unit) =
        ferry.launch {
            runCatching { work() }.onFailure { problem = it.problem() }
            ferry.syncs.reload()
        }

    @Composable
    fun Entry(
        words: String,
        icon: Int,
        color: Color = Color.Unspecified,
        work: () -> Unit,
    ) = DropdownMenuItem(
        text = { Text(words, color = color) },
        leadingIcon = { Symbol(icon) },
        onClick = {
            onDismiss()
            work()
        },
    )

    @Composable
    fun Entry(
        words: Int,
        icon: Int,
        color: Color = Color.Unspecified,
        work: () -> Unit,
    ) = Entry(stringResource(words), icon, color, work)
    DropdownMenu(shown, onDismiss) {
        val start = SyncStart.of(sync, syncs, places)
        if (start.isOffered) {
            Entry(start.words(), start.icon) { if (start == SyncStart.Review) onReview() else act(sync, start) }
        }
        if (start != SyncStart.Stop && start != SyncStart.Review) {
            Entry(R.string.preview_title, R.drawable.ic_list, work = onReview)
        }
        Entry(R.string.sync_history, R.drawable.ic_history, work = onHistory)
        Entry(R.string.trash_title, R.drawable.ic_delete) { onList(SyncList.TRASH) }
        Entry(R.string.sync_rename, R.drawable.ic_edit) { renames = true }
        Entry(R.string.options, R.drawable.ic_settings) { onList(SyncList.OPTIONS) }
        if (start !is SyncStart.Moving) {
            Entry(
                if (enabled) R.string.sidebar_turn_off else R.string.sidebar_turn_on,
                if (enabled) R.drawable.ic_pause else R.drawable.ic_play_circle,
            ) { attempt { ferry.syncs.turn(id, !enabled) } }
        }
        val at = syncs.syncs.indexOfFirst { it.sync.id == id }
        if (at > 0) Entry(R.string.order_up, R.drawable.ic_expand_less) { attempt { ferry.syncs.move(id, -1) } }
        if (at in 0 until syncs.syncs.lastIndex) {
            Entry(R.string.order_down, R.drawable.ic_expand_more) { attempt { ferry.syncs.move(id, 1) } }
        }
        Entry(R.string.sync_remove, R.drawable.ic_do_not_disturb_on, MaterialTheme.colorScheme.error) { removes = true }
    }
    if (renames) {
        NameDialog(
            stringResource(R.string.sync_rename_title),
            stringResource(R.string.rename),
            sync.sync.settings.name,
            onDismiss = { renames = false },
        ) { name -> attempt { ferry.syncs.edit(id, sync.sync.settings.copy(name = name)) } }
    }
    if (removes) {
        RemoveSyncDialog(ferry, sync, { removes = false }) { emptyTrash ->
            attempt { ferry.core.removeSync(id, emptyTrash) }
        }
    }
    ProblemDialog(problem, { problem = null })
}

/** Asks before a sync goes: its files stay, and what its trash holds can go with it. */
@Composable
fun RemoveSyncDialog(
    ferry: Ferry,
    sync: SyncOverview,
    onDismiss: () -> Unit,
    onRemove: (emptyTrash: Boolean) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val trash by produceState<TrashSummary?>(null, sync.sync.id) {
        quietly { value = ferry.core.syncTrashSummary(sync.sync.id) }
    }
    val held = trash?.takeIf { it.entries > 0u }
    // Emptying opens every folder, so that a locked vault would fail the removal.
    val empties = held != null && places.vaultToOpen(sync) == null && places.lockedVault(sync) == null
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.sync_remove_named, sync.sync.settings.name)) },
        text = {
            val body = stringResource(R.string.sync_remove_body)
            val more =
                held?.let {
                    val count = it.entries.toInt()
                    pluralStringResource(R.plurals.sync_remove_trash, count, count, bytes(context, it.bytes))
                }
            Text(listOfNotNull(body, more).joinToString(" "))
        },
        confirmButton = {
            Column(horizontalAlignment = Alignment.End) {
                TextButton({
                    onDismiss()
                    onRemove(false)
                }) { Text(stringResource(R.string.sync_remove_confirm), color = MaterialTheme.colorScheme.error) }
                if (empties) {
                    TextButton({
                        onDismiss()
                        onRemove(true)
                    }) { Text(stringResource(R.string.sync_remove_empty), color = MaterialTheme.colorScheme.error) }
                }
                TextButton(onDismiss) { Text(stringResource(R.string.cancel)) }
            }
        },
    )
}
