package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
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
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.ends
import com.roadwaffle.ferry.runtime.folder
import com.roadwaffle.ferry.runtime.lockedVault
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.SyncList
import com.roadwaffle.ferry.ui.browse.MenuItem
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.connections.OpenTailscale
import com.roadwaffle.ferry.ui.connections.SignInAgain
import com.roadwaffle.ferry.ui.connections.stateWords
import com.roadwaffle.ferry.ui.connections.waitsForTailscale
import com.roadwaffle.ferry.ui.places.FolderWayRow
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.advice
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.conditionWords
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.line
import com.roadwaffle.ferry.words.oneLine
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.waitingWords
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.SyncTarget
import uniffi.ferry_ffi.SyncWarning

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
    onRun: (Long) -> Unit,
    /** Opens with what it did in sight. */
    atHistory: Boolean = false,
) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val sync = state.sync(id)
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val sides = sync?.ends
    val withLocalNetwork = rememberLocalNetwork(needed = sides != null && !places.areOffLocalNetwork(sides))
    val act = rememberSyncStarter(ferry)
    val removed = stringResource(R.string.place_removed)
    val names = sync?.let { ferry.syncs.names(it, removed) }
    val held = rememberCounts(ferry, id, sync?.lastRun?.id)
    var runs by remember { mutableStateOf<List<RunRecord>>(emptyList()) }
    var older by remember { mutableStateOf<Long?>(null) }
    val list = rememberLazyListState()
    var shownHistory by rememberSaveable { mutableStateOf(!atHistory) }
    LaunchedEffect(runs) {
        if (shownHistory || runs.isEmpty()) return@LaunchedEffect
        // It is at the end, with nothing below it but the runs.
        withFrameNanos {}
        val end = list.layoutInfo.totalItemsCount - runs.size - if (older == null) 1 else 2
        list.scrollToItem(end.coerceAtLeast(0))
        shownHistory = true
    }
    var removes by remember { mutableStateOf(false) }
    var resets by remember { mutableStateOf(false) }
    var adds by remember { mutableStateOf(false) }
    var leaves by remember { mutableStateOf<SyncTarget?>(null) }

    /** A folder that is added, and the other syncs that have it too. */
    var shared by remember { mutableStateOf<Pair<Long, List<SyncWarning>>?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    LaunchedEffect(sync?.lastRun) {
        runCatching { ferry.core.syncRuns(id, null, HISTORY) }.onSuccess {
            runs = it.runs
            older = it.next
        }
    }

    fun attempt(work: suspend () -> Unit) {
        scope.launch {
            runCatching { work() }.onFailure { problem = it.problem() }
            ferry.syncs.reload()
        }
    }
    if (adds && sync != null) {
        fun add(find: suspend () -> Long) {
            adds = false
            attempt {
                val place = find()
                val hub = sync.sync.settings.hubLocationId
                val others = sync.targets.map { it.locationId } + place
                val also = ferry.core.checkSyncFolders(hub, others, id)
                if (also.isEmpty()) ferry.core.addSyncTarget(id, place) else shared = place to also
                ferry.places.reload()
            }
        }
        val name = sync.sync.settings.name
        ChooseDestination(
            ferry,
            title = stringResource(R.string.new_more),
            confirm = stringResource(R.string.picker_use),
            onCancel = { adds = false },
            offers = { !places.isOnCard(it.id) },
            above = {
                if (places.storageAllowed) {
                    Row(
                        title = stringResource(R.string.new_on_phone),
                        icon = R.drawable.ic_create_new_folder,
                        detail = stringResource(R.string.new_on_phone_body),
                        onClick = { add { ferry.places.newVisibleFolder(name).id } },
                    )
                }
                Row(
                    title = stringResource(R.string.new_hidden),
                    icon = R.drawable.ic_visibility_off,
                    detail = stringResource(R.string.new_hidden_body),
                    modifier = Modifier.testTag("add-hidden"),
                    onClick = { add { ferry.places.newHiddenFolder(name).id } },
                )
            },
        ) { location, path ->
            add {
                if (path.isEmpty()) location else ferry.core.addSyncFolder(location, path, createFolder = false).id
            }
        }
        return
    }
    val appsMayAsk by produceState(false) { quietly { value = ferry.automation.isAllowed() } }
    val asks by Destination.asksToRun.collectAsStateWithLifecycle()
    if (asks == id && sync != null) {
        ConfirmDialog(
            title = stringResource(R.string.link_run_title, sync.sync.settings.name),
            body = stringResource(R.string.link_run_body),
            confirm = stringResource(R.string.sync_now),
            onDismiss = { Destination.asksToRun.value = null },
        ) { withLocalNetwork { ferry.quick.run(id) } }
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
        val start = SyncStart.of(sync, state, places)
        OnKey(Key.SYNC) {
            // It starts, and never stops, what the button does.
            if (start == SyncStart.Review) {
                onReview(id)
            } else if (start != SyncStart.Stop) {
                act(sync, start)
            }
        }
        LazyColumn(Modifier.padding(padding).testTag("sync"), list, contentPadding = readable()) {
            item {
                val standing = state.standings[id]
                val vault = places.lockedVault(sync)?.vault?.name
                Row(
                    title = status.line(context, sync, standing, vault),
                    icon = status.icon(),
                    tint = status.color(),
                    modifier = Modifier.testTag("status"),
                    detail =
                        listOfNotNull(
                            if (live == null) status.advice(context, sync, standing) else null,
                            runsLine(sync, standing, live != null),
                        ).joinToString("\n").ifEmpty { null },
                    lines = Int.MAX_VALUE,
                )
                if (live != null) {
                    LiveProgress(live, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                    LivePairs(live) { pair ->
                        places.name(sync.targets.firstOrNull { it.pairId == pair }?.locationId ?: 0, removed)
                    }
                }
                val waitsFor = (status as? SyncStatus.Waiting)?.detail ?: (status as? SyncStatus.Overdue)?.waitingFor
                if (waitsForTailscale(waitsFor)) OpenTailscale()
            }
            (state.refused[id]?.problem() ?: (status as? SyncStatus.Failed)?.code?.let(::failure))?.let {
                item { ProblemRow(it) }
            }
            item {
                val wide = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("sync-now")
                val press = { if (start == SyncStart.Review) onReview(id) else act(sync, start) }
                if (start == SyncStart.Stop) {
                    OutlinedButton(press, wide) { Text(start.words()) }
                } else {
                    // It keeps its place while the folder moves: nothing below it jumps under the finger.
                    Button(press, wide, enabled = start.isOffered) {
                        Text(start.words(), textAlign = TextAlign.Center)
                    }
                }
            }
            item { TurnOffStopped(ferry, sync) }
            if (live == null && status != SyncStatus.NeedsApproval && status !is SyncStatus.Moving) {
                item {
                    Row(
                        title = stringResource(R.string.preview_title),
                        icon = R.drawable.ic_list,
                        detail = stringResource(R.string.preview_line),
                        onClick = { onReview(id) },
                    )
                }
            }
            sync.lastRun?.takeIf { live == null }?.let { last ->
                item {
                    Row(
                        title = stringResource(R.string.sync_last_run),
                        icon = R.drawable.ic_history,
                        detail = last.line(context, names) + "\n" + ago(context, last.endedMs ?: last.startedMs),
                        modifier = Modifier.testTag("last-run"),
                        onClick = { onRun(last.id) },
                    )
                }
            }
            item {
                SectionTitle(R.string.sync_folders)
                FolderRow(places, sync.sync.settings.hubLocationId, onFolder)
                places.location(sync.sync.settings.hubLocationId)?.let { FolderWayRow(ferry, it) }
                SignInAgain(ferry, sync.sync.settings.hubLocationId, drive = true)
            }
            items(sync.targets, key = { "target-${it.pairId}" }) { target ->
                FolderRow(
                    places,
                    target.locationId,
                    onFolder,
                    target,
                    // The last one goes with the sync itself.
                    onRemove = if (sync.targets.size > 1) ({ leaves = target }) else null,
                ) { on -> attempt { ferry.core.setSyncTargetEnabled(target.pairId, on) } }
                places.location(target.locationId)?.let { FolderWayRow(ferry, it) }
                SignInAgain(ferry, target.locationId, drive = true)
            }
            item {
                Row(
                    title = stringResource(R.string.new_more),
                    icon = R.drawable.ic_add_circle,
                    onClick = { adds = true },
                )
                val mode = sync.sync.settings.mode
                Row(
                    title = stringResource(mode.title()),
                    icon = mode.icon(),
                    detail = stringResource(mode.oneLine()),
                    onClick = { onList(id, SyncList.OPTIONS) },
                )
            }
            item {
                SectionTitle(R.string.when_title)
                val settings = sync.sync.settings
                WhenRows(settings.triggers, appsMayAsk = appsMayAsk) { triggers ->
                    attempt { ferry.syncs.edit(id, settings.copy(triggers = triggers)) }
                }
                Row(
                    title = stringResource(R.string.conditions_title),
                    icon = R.drawable.ic_wifi,
                    detail = conditionWords(context, settings.conditions),
                    modifier = Modifier.testTag("conditions"),
                    onClick = { onList(id, SyncList.OPTIONS) },
                )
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
                    trailing = held.trash?.let { { Text(bytes(context, it)) } },
                )
                Row(
                    title = stringResource(R.string.skipped_title),
                    icon = R.drawable.ic_visibility_off,
                    detail = stringResource(R.string.skipped_line),
                    onClick = { onList(id, SyncList.SKIPPED) },
                    trailing = held.notSynced.takeIf { it > 0 }?.let { { Text(it.toString()) } },
                )
                Row(
                    title = stringResource(R.string.sync_is_on),
                    icon = R.drawable.ic_sync,
                    detail = stringResource(R.string.sync_is_on_body),
                    modifier = Modifier.switched(sync.sync.settings.enabled),
                    onClick = {
                        attempt { ferry.syncs.turn(id, !sync.sync.settings.enabled) }
                    },
                    trailing = { Switch(sync.sync.settings.enabled, onCheckedChange = null) },
                )
                Row(
                    title = stringResource(R.string.sync_reset),
                    icon = R.drawable.ic_refresh,
                    detail = stringResource(R.string.sync_reset_line),
                    onClick = { resets = true },
                )
                TextButton({ removes = true }, Modifier.padding(horizontal = 8.dp, vertical = 8.dp)) {
                    Text(stringResource(R.string.sync_remove), color = MaterialTheme.colorScheme.error)
                }
            }
            item(key = "history") { SectionTitle(R.string.sync_history) }
            if (runs.isEmpty()) item { Note(stringResource(R.string.sync_history_none)) }
            items(runs, key = { "run-${it.id}" }) { run ->
                Row(
                    title = run.line(context, names),
                    icon = R.drawable.ic_history,
                    detail = ago(context, run.startedMs),
                    onClick = { onRun(run.id) },
                )
            }
            older?.let { from ->
                item {
                    TextButton({
                        attempt {
                            val page = ferry.core.syncRuns(id, from, HISTORY)
                            runs = runs + page.runs
                            older = page.next
                        }
                    }, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.run_older)) }
                }
            }
        }
    }
    shared?.let { (place, also) ->
        SharedFolders(ferry, also, { shared = null }) { attempt { ferry.core.addSyncTarget(id, place) } }
    }
    leaves?.let { target ->
        ConfirmDialog(
            title = stringResource(R.string.folder_leave_title),
            body = stringResource(R.string.folder_leave_body, places.name(target.locationId)),
            confirm = stringResource(R.string.folder_leave),
            destructive = true,
            onDismiss = { leaves = null },
        ) { attempt { ferry.core.removeSyncTarget(target.pairId) } }
    }
    if (resets) {
        ConfirmDialog(
            title = stringResource(R.string.sync_reset_title),
            body = stringResource(R.string.sync_reset_body),
            confirm = stringResource(R.string.sync_reset),
            onDismiss = { resets = false },
        ) { attempt { ferry.core.resetSync(id) } }
    }
    if (removes && sync != null) {
        RemoveSyncDialog(ferry, sync, { removes = false }) { emptyTrash ->
            attempt {
                ferry.core.removeSync(id, emptyTrash)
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
    /** One that can be left out for a while; the first folder cannot, which every run needs. */
    target: SyncTarget? = null,
    onRemove: (() -> Unit)? = null,
    onEnable: (Boolean) -> Unit = {},
) {
    val location = places.location(id)
    val top = places.known.firstOrNull { it.id == location?.parentLocationId } ?: location
    Row(
        title = places.name(id, stringResource(R.string.place_removed)),
        icon = top?.icon(places) ?: R.drawable.ic_warning,
        detail =
            listOfNotNull(target?.words(), places.connections[location?.connectionId]?.stateWords())
                .joinToString("\n")
                .ifEmpty { null },
        onClick = top?.let { { onFolder(it.id, location?.folder.orEmpty()) } },
        trailing =
            target?.let {
                {
                    var menu by remember { mutableStateOf(false) }
                    Box {
                        SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                        DropdownMenu(menu, { menu = false }) {
                            MenuItem(
                                if (it.enabled) R.string.folder_pause else R.string.folder_resume,
                                if (it.enabled) R.drawable.ic_pause else R.drawable.ic_play_circle,
                            ) {
                                menu = false
                                onEnable(!it.enabled)
                            }
                            if (onRemove != null) {
                                MenuItem(R.string.folder_leave, R.drawable.ic_do_not_disturb_on) {
                                    menu = false
                                    onRemove()
                                }
                            }
                        }
                    }
                }
            },
    )
}

/** How it is in this folder of the sync. */
@Composable
private fun SyncTarget.words(): String {
    val since = lastSuccessMs ?: lastRunMs
    return when {
        !enabled -> stringResource(R.string.folder_paused)
        firstRun && lastResult == RunResult.STOPPED_BY_GUARD -> stringResource(R.string.folder_first_approval)
        firstRun -> stringResource(R.string.folder_not_yet)
        lastResult == RunResult.WAITING -> stringResource(waitingWords(lastDetail))
        lastResult == RunResult.STOPPED_BY_GUARD -> stringResource(R.string.folder_approval)
        lastResult == RunResult.FAILED -> stringResource(R.string.folder_unfinished)
        lastResult == RunResult.DONE_WITH_ISSUES -> stringResource(R.string.status_problems)
        since == null -> stringResource(R.string.status_not_run)
        else -> stringResource(R.string.folder_synced, ago(LocalContext.current, since))
    }
}

/** What stands beside Trash and Not Synced: how much the one holds, and how many the other. */
private data class Counts(
    val trash: ULong? = null,
    val notSynced: Int = 0,
)

@Composable
private fun rememberCounts(
    ferry: Ferry,
    syncId: Long,
    lastRun: Long?,
): Counts {
    val skipped by ferry.skips.state.collectAsStateWithLifecycle()
    val counts by produceState(Counts(), syncId, lastRun, skipped) {
        quietly {
            val trash = ferry.core.syncTrashSummary(syncId)
            val list = NotSynced.of(ferry.core.skippedFolders(syncId), ferry.core.exclusions(syncId))
            value = Counts(trash.bytes.takeIf { trash.entries > 0u }, list.size)
        }
    }
    return counts
}

private const val HISTORY = 20u
