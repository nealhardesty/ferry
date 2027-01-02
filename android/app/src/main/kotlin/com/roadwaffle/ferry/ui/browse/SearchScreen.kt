package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.runtime.carrying
import com.roadwaffle.ferry.ui.NewSyncRoute
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.FileNameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.renaming
import com.roadwaffle.ferry.ui.drive.isDrivePage
import com.roadwaffle.ferry.ui.syncs.QuickSyncItems
import com.roadwaffle.ferry.ui.viewers.closesWithVault
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemPlace

/** What was found below a folder, with all that can be done with each of it there and then (SPEC §17.1). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    /** Whether hidden files are shown in that folder, and so found here. */
    showHidden: Boolean,
    onBack: () -> Unit,
    onFolder: (String) -> Unit,
    onView: (Long, String) -> Unit,
) {
    if (closesWithVault(ferry, locationId, isFile = false, onBack)) return
    val model = viewModel { SearchModel(ferry.core, locationId, path, showHidden, ferry.events) }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val focus = remember { FocusRequester() }
    val keyboard = LocalFocusManager.current
    val place = places.name(locationId)
    val here = if (path.isEmpty() || state.everywhere) place else lastName(path)
    val deeds = rememberFoundDeeds(ferry, locationId, path, onFolder, onView)
    Scaffold(topBar = {
        TopAppBar(
            title = {
                TextField(
                    state.query,
                    model::setQuery,
                    Modifier.fillMaxWidth().focusRequester(focus).testTag("query"),
                    placeholder = { Text(stringResource(R.string.search_in, here), maxLines = 1) },
                    trailingIcon = {
                        if (state.query.isNotEmpty()) {
                            SymbolButton(R.drawable.ic_close, R.string.search_clear) { model.setQuery("") }
                        }
                    },
                    singleLine = true,
                )
            },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        Column(Modifier.padding(padding)) {
            // At the top of a place both would be the same.
            if (path.isNotEmpty()) {
                Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        !state.everywhere,
                        { model.setEverywhere(false) },
                        { Text(stringResource(R.string.search_here)) },
                        Modifier.testTag("search-here"),
                    )
                    FilterChip(
                        state.everywhere,
                        { model.setEverywhere(true) },
                        { Text(place, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        Modifier.testTag("search-everywhere"),
                    )
                }
            }
            if (state.query.isBlank()) return@Column Note(stringResource(R.string.search_note))
            Standing(state, model::stop)
            if (state.found.isEmpty() && !state.searching && !state.stopped && state.problem == null) {
                EmptyState(R.drawable.ic_search, stringResource(R.string.search_none), null)
            }
            val list = rememberLazyListState()
            LaunchedEffect(list.isScrollInProgress) { if (list.isScrollInProgress) keyboard.clearFocus() }
            LazyColumn(Modifier.testTag("found"), list) {
                items(state.found, key = { it.path }) { item ->
                    ItemRow(ferry.thumbnails, deeds(item), Modifier.testTag("hit"))
                }
                state.problem?.takeIf { !state.searching }?.let { problem ->
                    item(key = "problem") {
                        Note(stringResource(R.string.search_part))
                        ProblemRow(problem)
                    }
                }
            }
        }
    }
    // Only the first time: coming back from a file, the keyboard would cover what was found.
    var asked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (!asked) focus.requestFocus()
        asked = true
    }
}

/** How many there are, or that it still looks, with the way to end that. */
@Composable
private fun Standing(
    state: SearchState,
    onStop: () -> Unit,
) = Column {
    val count = state.found.size
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            if (state.searching) {
                stringResource(R.string.search_running)
            } else if (count > 0) {
                pluralStringResource(R.plurals.search_count, count, count)
            } else {
                ""
            },
            Modifier
                .weight(1f)
                .semantics {
                    heading()
                    liveRegion = LiveRegionMode.Polite
                }.testTag("search-count"),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.titleSmall,
        )
        if (state.searching) TextButton(onStop) { Text(stringResource(R.string.stop)) }
    }
    if (state.searching) LinearProgressIndicator(Modifier.fillMaxWidth())
}

/** What each row of the results does: the same as in its folder, and the way there. */
@Composable
private fun rememberFoundDeeds(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onFolder: (String) -> Unit,
    onView: (Long, String) -> Unit,
): (BrowseItem) -> Shown {
    val nav = LocalNavigator.current
    // The folder it was begun in does the renaming and the rest, and says what could not be done.
    val model = viewModel(key = "found-in") { FolderModel(ferry.core, ferry.events, locationId, path) }
    val folder by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val opener = rememberFileOpener(ferry, onView)
    val showInFolder = rememberShowInFolder { _, folder -> onFolder(folder) }
    val share = rememberSharer(ferry)
    val withNetwork = rememberLocalNetwork()
    var acts by remember { mutableStateOf<Act?>(null) }
    var info by remember { mutableStateOf<BrowseItem?>(null) }
    var renames by remember { mutableStateOf<BrowseItem?>(null) }
    acts?.let { act -> ActOn(ferry, act, onDismiss = { acts = null }) { acts = null } }
    info?.let { InfoSheet(ferry, it) { info = null } }
    renames?.let { item ->
        FileNameDialog(renaming(item.name, model.namesBeside(item)), { renames = null }) { model.rename(item, it) }
    }
    ProblemDialog(folder.failed, model::failureSeen)
    return { item ->
        val open = { if (item.isDamaged) info = item else opener(item) }
        val only = Selection(locationId, listOf(item.path))
        Shown(
            item,
            onPage = if (isDrivePage(places, item)) open else null,
            git = null,
            model = model,
            onClick = { if (item.kind == ItemKind.FOLDER) onFolder(item.path) else open() },
            carried = syncs.carrying(places, locationId, item.path),
            syncItems = { dismiss ->
                QuickSyncItems(
                    ferry,
                    locationId,
                    item.path,
                    dismiss,
                    withNetwork,
                    { nav.navigate(NewSyncRoute(locationId, item.path)) },
                    { nav.navigate(UnlockVaultRoute(locationId, item.path, item.path)) },
                )
            },
            onSkip = { out -> ferry.skip(item, out) },
            ticked = null,
            onShare = { share(listOf(item)) },
            onOpenSource = item.source?.let { { opener(item) } },
            sourceName = item.source?.let { places.name(it.locationId) }.orEmpty(),
            onAct = { acts = Act(it, only) },
            across = null,
            onAcross = {},
            onOther = null,
            onCarry = { null },
            onInfo = { info = item },
            onSelect = null,
            onDuplicate = { model.trying { ferry.transfers.duplicate(locationId, item.path) } },
            onCompress = { model.trying { ferry.transfers.compress(only) } },
            onExtract = { model.trying { ferry.transfers.extract(ItemPlace(locationId, item.path)) } },
            onRename = { renames = item },
            favors = places.mayFavor(locationId, item.path),
            where = parentPath(item.path).replace("/", " › ").ifEmpty { places.name(locationId) },
            onFolder =
                { showInFolder(ItemPlace(locationId, item.path)) }.takeIf { places.canOpen(locationId) },
        )
    }
}
