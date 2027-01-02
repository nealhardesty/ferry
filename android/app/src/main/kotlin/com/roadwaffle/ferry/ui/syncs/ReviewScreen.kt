package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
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
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.ends
import com.roadwaffle.ferry.runtime.lockedVault
import com.roadwaffle.ferry.runtime.vaultAround
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Heading
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.filterTitle
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.line
import com.roadwaffle.ferry.words.sentence
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.waitingAdvice
import com.roadwaffle.ferry.words.waitingWords
import com.roadwaffle.ferry.words.why
import com.roadwaffle.ferry.words.words
import uniffi.ferry_ffi.PairPlan
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.SyncAction
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultStatus
import com.roadwaffle.ferry.ui.common.Row as ListRow

/**
 * What a run would do, folder by folder, with the reason beside every file, why it needs approval when it does, and
 * the button that does it (SPEC §16.2). Nothing is changed by looking. It stays while the changes are made, and says
 * what came of them.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReviewScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
    onRun: (Long) -> Unit,
) {
    val model = viewModel { ReviewModel(ferry.core, syncId, ferry.events) }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val sync = syncs.sync(syncId)
    val live = syncs.live[syncId]
    val ends = sync?.ends
    val withNetwork = rememberLocalNetwork(needed = ends != null && !places.areOffLocalNetwork(ends))
    val openVault = vaultOpener()
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(stringResource(R.string.review_title))
                },
                navigationIcon = { BackButton(onBack) },
            )
        },
        bottomBar = {
            ReviewButtons(
                state,
                live,
                onStop = { ferry.syncs.stop(syncId) },
            ) { withNetwork { model.go(ferry.syncs) { ferry.quick.review(syncId) } } }
        },
    ) { padding ->
        PullToRefreshBox(
            isRefreshing = state.loading && state.pairs != null && live == null,
            onRefresh = model::load,
            modifier = Modifier.padding(padding).fillMaxSize(),
        ) {
            LazyColumn(Modifier.fillMaxSize().testTag("review"), contentPadding = readable()) {
                content(state, model, sync, places, live, onRun) { openVault(it, null) }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen) {
        withNetwork { model.go(ferry.syncs) { ferry.quick.review(syncId) } }
    }
}

private fun LazyListScope.content(
    state: ReviewState,
    model: ReviewModel,
    sync: SyncOverview?,
    places: PlacesState,
    live: LiveRun?,
    onRun: (Long) -> Unit,
    onUnlock: (VaultStatus) -> Unit,
) {
    item(key = "head") {
        if (sync != null) {
            ListRow(
                title = sync.sync.settings.name,
                icon =
                    sync.sync.settings.mode
                        .icon(),
                detail = foldersLine(sync, names(places, sync, null)),
            )
        }
        if (live != null) LiveProgress(live, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        state.ending?.let { Ending(it, names(places, sync, null), onRun) }
        if (state.pairs != null && live == null && !state.working) headline(state)?.let { Note(stringResource(it)) }
    }
    state.problem?.let { problem ->
        item(key = "problem") {
            ProblemRow(problem)
            val vault = sync?.takeIf { state.needsVault }?.let(places::lockedVault)
            if (vault != null) {
                Button({ onUnlock(vault) }, Modifier.padding(16.dp).testTag("review-unlock")) {
                    Text(stringResource(R.string.plan_unlock, vault.vault.name))
                }
                return@item
            }
            Button(model::load, Modifier.padding(16.dp)) { Text(stringResource(R.string.try_again)) }
        }
    }
    val pairs = state.pairs
    if (pairs == null) {
        if (state.problem == null) item { Waiting(Modifier.padding(24.dp), R.string.review_working) }
        return
    }
    if (state.firstRun && state.ending == null) {
        item(key = "first") {
            ListRow(
                title = stringResource(R.string.plan_first_title),
                icon = R.drawable.ic_check_circle,
                tint = MaterialTheme.colorScheme.primary,
                detail = stringResource(R.string.plan_first_body),
            )
        }
    }
    if (state.stops.isNotEmpty()) {
        item(key = "why") {
            SectionTitle(R.string.plan_why)
            val context = LocalContext.current
            for (stop in state.stops) {
                ListRow(
                    title = stringResource(stop.guard.title()),
                    icon = R.drawable.ic_warning,
                    tint = MaterialTheme.colorScheme.tertiary,
                    detail = stop.guard.sentence(context, names(places, sync, stop.pairId)),
                    // Why it stopped is what a person decides by: never cut.
                    lines = Int.MAX_VALUE,
                )
            }
            Note(stringResource(R.string.plan_why_note))
            HelpLink(HelpTopic.SYNC, at = "safety-checks")
        }
    }
    for (pair in pairs) {
        item(key = "pair-${pair.pairId}") {
            val other = places.name(pair.locationId, stringResource(R.string.place_removed))
            Heading(stringResource(R.string.plan_in, other))
            Summary(pair, names(places, sync, pair.pairId), sync?.sync?.settings?.useTrash != false)
            val vault = places.vaultAround(pair.locationId) ?: sync?.let { places.vaultAround(it.ends.first()) }
            if (pair.waiting != null && vault != null && (!vault.unlocked || vault.skippingUnreadable)) {
                Button({ onUnlock(vault) }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Text(stringResource(R.string.plan_unlock, vault.vault.name))
                }
            }
        }
    }
    files(state, model, sync, places)
}

/** The files of one folder's plan, each with what is done to it and why. */
private fun LazyListScope.files(
    state: ReviewState,
    model: ReviewModel,
    sync: SyncOverview?,
    places: PlacesState,
) {
    val pair = state.pair ?: return
    if (pair.waiting != null || pair.items == 0u) return
    item(key = "files") {
        val count = state.total.toInt()
        Heading(
            state.action?.let { stringResource(it.filterTitle()) }
                ?: pluralStringResource(R.plurals.plan_items, count, count),
        )
        val several = state.pairs.orEmpty()
        if (several.size > 1) {
            val removed = stringResource(R.string.place_removed)
            Choice(places.name(pair.locationId, removed), R.drawable.ic_folder) { done ->
                for (one in several) {
                    DropdownMenuItem({ Text(places.name(one.locationId, removed)) }, {
                        done()
                        model.show(one.pairId)
                    })
                }
            }
        }
        ListRow(
            title = stringResource(R.string.plan_changes_only),
            icon = R.drawable.ic_list,
            detail = stringResource(R.string.plan_changes_only_note),
            modifier = Modifier.switched(state.changesOnly).testTag("changes-only"),
            onClick = { model.changesOnly(!state.changesOnly) },
            trailing = { Switch(state.changesOnly, onCheckedChange = null) },
        )
        val actions = state.actions(sync?.sync?.settings?.useTrash != false)
        if (actions.size > 1 || SyncAction.SKIP in actions || SyncAction.CONFLICT in actions) {
            Choice(
                stringResource(state.action?.filterTitle() ?: R.string.plan_everything),
                R.drawable.ic_visibility,
                Modifier.testTag("plan-filter"),
            ) { done ->
                for (action in listOf<SyncAction?>(null) + actions) {
                    DropdownMenuItem(
                        text = { Text(stringResource(action?.filterTitle() ?: R.string.plan_everything)) },
                        leadingIcon = { if (action == state.action) Symbol(R.drawable.ic_check) },
                        onClick = {
                            done()
                            model.only(action)
                        },
                    )
                }
            }
        }
    }
    itemsIndexed(state.items, key = { at, item -> "file-$at-${item.path}" }) { _, item ->
        val context = LocalContext.current
        val names = names(places, sync, pair.pairId)
        ListRow(
            title = item.path,
            icon = item.action.icon(),
            lines = 3,
            tint = if (item.isChange) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            detail = item.words(context, names) + "\n" + item.why(context, names),
        )
    }
    if (state.next != null) {
        item(key = "more") {
            TextButton(model::more, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.run_more)) }
        }
    }
    if (state.items.isEmpty() && !state.loading && !state.listing) {
        item(key = "none") {
            val none = state.changesOnly && state.action == null
            Note(stringResource(if (none) R.string.plan_no_changes else R.string.plan_none_of_these))
        }
    }
}

/** A row that says what is chosen and opens the rest. */
@Composable
private fun Choice(
    chosen: String,
    icon: Int,
    modifier: Modifier = Modifier,
    items: @Composable (done: () -> Unit) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    ListRow(
        title = chosen,
        icon = icon,
        modifier = modifier,
        onClick = { open = true },
        trailing = {
            Box {
                Symbol(R.drawable.ic_expand_more)
                DropdownMenu(open, { open = false }) { items { open = false } }
            }
        },
    )
}

private fun headline(state: ReviewState): Int? =
    when {
        state.allWaiting && state.pairs.orEmpty().any { it.failure() != null } -> R.string.plan_unreadable

        state.allWaiting -> R.string.plan_waiting

        state.isEmpty && !state.needsApproval -> R.string.review_none.takeIf { state.ending == null }

        // The reasons below say it, with what to do.
        state.stops.isNotEmpty() -> null

        else -> R.string.preview_body
    }

@Composable
private fun names(
    places: PlacesState,
    sync: SyncOverview?,
    pairId: Long?,
): SideNames {
    val removed = stringResource(R.string.place_removed)
    val target = sync?.targets?.firstOrNull { pairId == null || it.pairId == pairId }
    return SideNames(
        first = sync?.let { places.name(it.sync.settings.hubLocationId, removed) } ?: removed,
        other = target?.let { places.name(it.locationId, removed) } ?: removed,
    )
}

@Composable
private fun Ending(
    ending: ReviewEnding,
    names: SideNames,
    onRun: (Long) -> Unit,
) = when (ending) {
    ReviewEnding.Moved -> {
        ListRow(
            title = stringResource(R.string.plan_moved_title),
            icon = R.drawable.ic_refresh,
            tint = MaterialTheme.colorScheme.tertiary,
            detail = stringResource(R.string.plan_moved_body),
            modifier = Modifier.testTag("plan-moved"),
        )
    }

    is ReviewEnding.Ran -> {
        val run = ending.run
        val good = run.result == RunResult.DONE
        ListRow(
            title = stringResource(run.ended()),
            icon = if (good) R.drawable.ic_check_circle else R.drawable.ic_info,
            tint = if (good) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.tertiary,
            detail = run.line(LocalContext.current, names),
            modifier = Modifier.testTag("plan-result"),
            onClick = { onRun(run.id) },
            trailing = { Symbol(R.drawable.ic_chevron_right) },
        )
    }
}

private fun RunRecord.ended(): Int =
    when (result) {
        RunResult.DONE, null -> R.string.done
        RunResult.DONE_WITH_ISSUES -> R.string.status_problems
        RunResult.WAITING -> waitingWords(detail)
        RunResult.STOPPED_BY_GUARD -> R.string.status_needs_approval
        RunResult.FAILED -> if (errorCode == "cancelled") R.string.status_stopped else R.string.status_failed
    }

/** One folder's plan in numbers: copies each way, what goes to trash, conflicts, and the sizes. */
@Composable
private fun Summary(
    pair: PairPlan,
    names: SideNames,
    useTrash: Boolean,
) {
    val context = LocalContext.current

    @Composable
    fun line(
        count: ULong,
        words: Int,
        icon: Int,
        size: ULong = 0u,
        place: String = "",
    ) {
        if (count == 0uL) return
        ListRow(
            title = pluralStringResource(words, count.toInt(), count.toInt(), place),
            icon = icon,
            detail = if (size > 0u) bytes(context, size) else null,
            lines = 4,
        )
    }
    val waiting = pair.waiting
    val plan = pair.summary
    if (waiting != null) {
        pair.failure()?.let { return ProblemRow(it) }
        return ListRow(
            stringResource(waitingWords(waiting)),
            R.drawable.ic_schedule,
            detail = stringResource(waitingAdvice(waiting)),
        )
    }
    if (pair.changes == 0u && plan.openConflicts == 0uL) {
        ListRow(stringResource(R.string.plan_nothing_here), R.drawable.ic_check_circle)
    }
    val out = if (useTrash) R.plurals.plan_trash else R.plurals.plan_delete
    line(plan.copyToTarget, R.plurals.plan_copy, R.drawable.ic_arrow_forward, plan.bytesToTarget, names.other)
    line(plan.copyToHub, R.plurals.plan_copy, R.drawable.ic_arrow_back, plan.bytesToHub, names.first)
    line(plan.removesOnTarget, out, R.drawable.ic_delete, place = names.other)
    line(plan.removesOnHub, out, R.drawable.ic_delete, place = names.first)
    line(plan.renames, R.plurals.plan_rename, R.drawable.ic_edit)
    line(plan.conflicts, R.plurals.plan_conflicts, R.drawable.ic_fork_right)
    line(plan.skips, R.plurals.plan_skips, R.drawable.ic_skip_next)
    line(pair.issues.toULong(), R.plurals.plan_issues, R.drawable.ic_error)
}

@Composable
private fun ReviewButtons(
    state: ReviewState,
    live: LiveRun?,
    onStop: () -> Unit,
    onGo: () -> Unit,
) = Row(
    Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 16.dp, vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(12.dp),
) {
    val wide = Modifier.weight(1f)
    when {
        live != null -> {
            OutlinedButton(onStop, wide.testTag("review-stop")) { Text(stringResource(R.string.stop)) }
        }

        state.canRun -> {
            Button(onGo, wide.testTag("approve")) {
                Text(stringResource(if (state.needsApproval) R.string.review_approve else R.string.sync_now))
            }
        }
    }
}
