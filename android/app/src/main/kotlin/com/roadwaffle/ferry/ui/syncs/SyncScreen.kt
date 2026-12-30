package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.folder
import com.roadwaffle.ferry.ui.SyncList
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.connections.SignInAgain
import com.roadwaffle.ferry.ui.connections.stateWords
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.line
import com.roadwaffle.ferry.words.moment
import com.roadwaffle.ferry.words.oneLine
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.waitingAdvice
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.RunRecord

/** One sync: how it is, its folders, what it did, and the switch that stops it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onReview: (Long) -> Unit,
    onList: (Long, SyncList) -> Unit,
    onFolder: (Long, String) -> Unit,
) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val sync = state.sync(id)
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val sides = sync?.let { listOf(it.sync.settings.hubLocationId) + it.targets.map { side -> side.locationId } }
    val withLocalNetwork = rememberLocalNetwork(needed = sides != null && !places.areOffLocalNetwork(sides))
    val names = sync?.let { ferry.syncs.names(it, stringResource(R.string.place_removed)) }
    var runs by remember { mutableStateOf<List<RunRecord>>(emptyList()) }
    var removes by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    LaunchedEffect(sync?.lastRun) {
        runCatching { ferry.core.syncRuns(id, null, HISTORY) }.onSuccess { runs = it.runs }
    }

    fun attempt(work: suspend () -> Unit) {
        scope.launch {
            runCatching { work() }.onFailure { problem = it.problem() }
            ferry.syncs.reload()
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        sync
                            ?.sync
                            ?.settings
                            ?.name
                            .orEmpty(),
                    )
                },
                navigationIcon = { BackButton(onBack) },
            )
        },
    ) { padding ->
        if (sync == null || names == null) {
            return@Scaffold if (state.loaded) {
                EmptyState(R.drawable.ic_sync, stringResource(R.string.sync_gone), null, Modifier.padding(padding))
            } else {
                Waiting(Modifier.padding(padding))
            }
        }
        val status = state.status(sync)
        val live = state.live[id]
        LazyColumn(Modifier.padding(padding).testTag("sync"), contentPadding = readable()) {
            item {
                Row(
                    title = stringResource(status.title()),
                    icon = status.icon(),
                    tint = status.color(),
                    modifier = Modifier.testTag("status"),
                    detail =
                        when (status) {
                            is SyncStatus.Waiting -> {
                                stringResource(waitingAdvice(status.detail))
                            }

                            is SyncStatus.Overdue -> {
                                stringResource(waitingAdvice(status.waitingFor))
                            }

                            SyncStatus.NotRunYet -> {
                                stringResource(R.string.sync_not_run_body)
                            }

                            SyncStatus.Syncing -> {
                                when {
                                    live?.fraction == null -> {
                                        stringResource(R.string.sync_comparing)
                                    }

                                    else -> {
                                        stringResource(
                                            R.string.sync_progress,
                                            live.done.toLong(),
                                            live.total.toLong(),
                                        ) +
                                            live.file?.let { "\n$it" }.orEmpty()
                                    }
                                }
                            }

                            else -> {
                                sync.lastRun?.let {
                                    "${it.line(context, names)}\n${ago(
                                        context,
                                        it.endedMs ?: it.startedMs,
                                    )}"
                                }
                            }
                        },
                )
                if (live != null) RunBar(live, Modifier.padding(horizontal = 16.dp))
            }
            (state.refused[id]?.problem() ?: (status as? SyncStatus.Failed)?.code?.let(::failure))?.let {
                item { ProblemRow(it) }
            }
            item {
                val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)
                when {
                    live != null -> {
                        OutlinedButton({ ferry.syncs.stop(id) }, wide) { Text(stringResource(R.string.stop)) }
                    }

                    status == SyncStatus.NeedsApproval -> {
                        Button({ onReview(id) }, wide) { Text(stringResource(R.string.sync_review_changes)) }
                    }

                    status == SyncStatus.Off -> {
                        Button({
                            attempt {
                                ferry.core.setSyncEnabled(id, true)
                                ferry.syncs.run(id)
                            }
                        }, wide) { Text(stringResource(R.string.sync_turn_on)) }
                    }

                    else -> {
                        Button({ withLocalNetwork { ferry.syncs.run(id) } }, wide.testTag("sync-now")) {
                            Text(stringResource(R.string.sync_now))
                        }
                    }
                }
            }
            item { SectionTitle(R.string.sync_folders) }
            items(listOf(sync.sync.settings.hubLocationId) + sync.targets.map { it.locationId }) { folder ->
                FolderRow(places, folder, onFolder)
                SignInAgain(ferry, folder, drive = true)
            }
            item {
                val mode = sync.sync.settings.mode
                Row(title = stringResource(mode.title()), icon = mode.icon(), detail = stringResource(mode.oneLine()))
            }
            item {
                SectionTitle(R.string.when_title)
                val settings = sync.sync.settings
                WhenRows(settings.triggers) { triggers ->
                    attempt { ferry.core.updateSync(id, settings.copy(triggers = triggers)) }
                }
                state.standings[id]?.nextRunMs?.let { next ->
                    if (settings.enabled) Note(stringResource(R.string.when_next, moment(context, next)))
                }
            }
            if (sync.openConflicts > 0u || sync.issues > 0u) {
                item {
                    SectionTitle(R.string.sync_problems)
                    val conflicts = sync.openConflicts.toInt()
                    val issues = sync.issues.toInt()
                    if (conflicts > 0) {
                        Row(
                            title = pluralStringResource(R.plurals.conflicts, conflicts, conflicts),
                            icon = R.drawable.ic_warning,
                            tint = MaterialTheme.colorScheme.tertiary,
                            detail = stringResource(R.string.conflicts_line),
                            onClick = { onList(id, SyncList.CONFLICTS) },
                        )
                    }
                    if (issues > 0) {
                        Row(
                            title = pluralStringResource(R.plurals.problems, issues, issues),
                            icon = R.drawable.ic_error,
                            tint = MaterialTheme.colorScheme.error,
                            detail = stringResource(R.string.problems_line),
                            onClick = { onList(id, SyncList.PROBLEMS) },
                        )
                    }
                }
            }
            item {
                SectionTitle(R.string.options)
                Row(
                    title = stringResource(R.string.option_more),
                    icon = R.drawable.ic_settings,
                    detail = stringResource(R.string.option_more_line),
                    onClick = { onList(id, SyncList.OPTIONS) },
                )
                Row(
                    title = stringResource(R.string.trash_title),
                    icon = R.drawable.ic_delete,
                    detail = stringResource(R.string.trash_line),
                    onClick = { onList(id, SyncList.TRASH) },
                )
                Row(
                    title = stringResource(R.string.skipped_title),
                    icon = R.drawable.ic_visibility_off,
                    detail = stringResource(R.string.skipped_line),
                    onClick = { onList(id, SyncList.SKIPPED) },
                )
                Row(
                    title = stringResource(R.string.sync_is_on),
                    icon = R.drawable.ic_sync,
                    detail = stringResource(R.string.sync_is_on_body),
                    trailing = {
                        Switch(sync.sync.settings.enabled, { on -> attempt { ferry.core.setSyncEnabled(id, on) } })
                    },
                )
                TextButton({ removes = true }, Modifier.padding(horizontal = 8.dp, vertical = 8.dp)) {
                    Text(stringResource(R.string.sync_remove), color = MaterialTheme.colorScheme.error)
                }
            }
            item { SectionTitle(R.string.sync_history) }
            if (runs.isEmpty()) item { Note(stringResource(R.string.sync_history_none)) }
            items(runs, key = { "run-${it.id}" }) { run ->
                Row(
                    title = run.line(context, names),
                    icon = R.drawable.ic_history,
                    detail = ago(context, run.startedMs),
                )
            }
        }
    }
    if (removes) {
        ConfirmDialog(
            title = stringResource(R.string.sync_remove_title),
            body = stringResource(R.string.sync_remove_body),
            confirm = stringResource(R.string.sync_remove_confirm),
            destructive = true,
            onDismiss = { removes = false },
        ) {
            attempt {
                ferry.core.removeSync(id, emptyTrash = false)
                onBack()
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}

@Composable
private fun FolderRow(
    places: PlacesState,
    id: Long,
    onFolder: (Long, String) -> Unit,
) {
    val location = places.location(id)
    val top = places.listed.firstOrNull { it.id == location?.parentLocationId } ?: location
    Row(
        title = places.name(id, stringResource(R.string.place_removed)),
        icon = top?.icon(places) ?: R.drawable.ic_warning,
        detail = places.connections[location?.connectionId]?.stateWords(),
        onClick = top?.let { { onFolder(it.id, location?.folder.orEmpty()) } },
    )
}

private const val HISTORY = 20u
