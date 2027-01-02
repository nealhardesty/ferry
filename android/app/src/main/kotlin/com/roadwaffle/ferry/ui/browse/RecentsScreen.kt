package com.roadwaffle.ferry.ui.browse

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.viewers.pdf.ReadingCaches
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.ReadingUnderWay
import uniffi.ferry_ffi.RecentPlace

private class RecentsLists(
    val underWay: List<ReadingUnderWay>,
    val files: List<RecentPlace>,
    val folders: List<RecentPlace>,
) {
    val isEmpty get() = underWay.isEmpty() && files.isEmpty() && folders.isEmpty()
}

/** What was open lately: documents that are being read, files, and folders (SPEC §16.2, §22.10). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RecentsScreen(
    ferry: Ferry,
    onOpen: (Long, String) -> Unit,
    onView: (Long, String) -> Unit,
) {
    val open = rememberPathOpener(ferry, onView, onOpen)
    val places by ferry.places.state.collectAsStateWithLifecycle()
    // A document was left, in the other pane too.
    val news by ferry.readingCaches.news.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var lists by remember { mutableStateOf<RecentsLists?>(null) }
    var gone by remember { mutableStateOf<ItemPlace?>(null) }

    val loading = remember { Mutex() }

    // One after the other: an answer from before a removal would put the row back.
    suspend fun load() =
        loading.withLock {
            var underWay = emptyList<ReadingUnderWay>()
            var recents = emptyList<RecentPlace>()
            quietly { underWay = ferry.core.readingUnderWay(ReadingCaches.LISTED) }
            quietly { recents = ferry.settings.recents(null, LIMIT) }
            lists = RecentsLists(underWay, recents.filter { !it.isFolder }, recents.filter { it.isFolder })
        }

    fun change(what: suspend () -> Unit) {
        scope.launch {
            quietly { what() }
            load()
            // No picture of what is not listed any more.
            ferry.readingCaches.sweep()
        }
    }

    fun view(place: ItemPlace) {
        scope.launch {
            // Only the phone answers at once. Of a server the viewer says what is the matter.
            val near = places.location(place.locationId)?.kind == LocationKind.DEVICE
            try {
                if (near) ferry.core.stat(place.locationId, place.path)
            } catch (_: FerryException.NotFound) {
                gone = place
                return@launch
            } catch (_: FerryException) {
                // The viewer says it, and what to do.
            }
            open(place.locationId, place.path)
        }
    }

    fun forget(place: ItemPlace) =
        change {
            ferry.core.removeRecent(place.locationId, place.path)
            ferry.core.removeReadingUnderWay(place.locationId, place.path)
        }
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    val kept = settings.values.filterKeys { it.startsWith("recents.") || it == Keys.CONTINUE_READING }
    LaunchedEffect(places, news, kept) { load() }
    val now = lists
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.nav_recents)) },
                navigationIcon = { BarButtons(onBack = null) },
                actions = {
                    if (now?.isEmpty == false) {
                        SymbolButton(R.drawable.ic_delete, R.string.recents_clear) {
                            change { ferry.core.clearRecents() }
                        }
                    }
                },
            )
        },
    ) { padding ->
        if (now == null) return@Scaffold
        if (now.isEmpty && settings.loaded && !settings.isOn(Keys.RECENTS)) {
            return@Scaffold EmptyState(
                R.drawable.ic_history,
                stringResource(R.string.recents_off),
                stringResource(R.string.recents_off_advice),
                Modifier.padding(padding),
                stringResource(R.string.recents_keep),
            ) { ferry.launch { ferry.settings.set(Keys.RECENTS, "true") } }
        }
        if (now.isEmpty) {
            return@Scaffold EmptyState(
                Drawing.WAKE,
                R.drawable.ic_history,
                stringResource(R.string.recents_none),
                stringResource(R.string.recents_none_advice),
                Modifier.padding(padding),
            )
        }
        LazyColumn(Modifier.padding(padding), contentPadding = readable()) {
            if (now.underWay.isNotEmpty()) {
                item("reading") { SectionTitle(R.string.reading_continue) }
                items(now.underWay, key = { "reading/${it.locationId}/${it.path}" }) { one ->
                    val place = ItemPlace(one.locationId, one.path)
                    Removable(
                        R.string.remove,
                        onFolder = { onOpen(one.locationId, parentPath(one.path)) },
                        onRemove = {
                            change { ferry.core.removeReadingUnderWay(one.locationId, one.path) }
                        },
                    ) { onMenu ->
                        val above = parentPath(one.path)
                        val name = places.name(one.locationId)
                        ReadingRow(ferry, one, if (above.isEmpty()) name else "$name/$above", onMenu) { view(place) }
                    }
                }
            }
            group(R.string.recents_files, now.files) { recent ->
                val place = ItemPlace(recent.locationId, recent.path)
                Removable(
                    R.string.recents_remove,
                    onFolder = { onOpen(recent.locationId, parentPath(recent.path)) },
                    onRemove = { change { ferry.core.removeRecent(recent.locationId, recent.path) } },
                ) { onMenu ->
                    Row(
                        title = lastName(recent.path),
                        icon = symbolOf(recent.path),
                        modifier = Modifier.background(MaterialTheme.colorScheme.surface),
                        detail =
                            stringResource(
                                R.string.home_state,
                                places.name(recent.locationId),
                                ago(context, recent.openedMs),
                            ),
                        onLongClick = onMenu,
                        onClick = { view(place) },
                    )
                }
            }
            group(R.string.recents_folders, now.folders) { recent ->
                val name = places.name(recent.locationId)
                Removable(
                    R.string.recents_remove,
                    onFolder = null,
                    onRemove = { change { ferry.core.removeRecent(recent.locationId, recent.path) } },
                ) { onMenu ->
                    Row(
                        title = lastName(recent.path).ifEmpty { name },
                        icon = R.drawable.ic_folder,
                        modifier = Modifier.background(MaterialTheme.colorScheme.surface),
                        detail = stringResource(R.string.home_state, name, ago(context, recent.openedMs)),
                        onLongClick = onMenu,
                        onClick = { onOpen(recent.locationId, recent.path) },
                    )
                }
            }
        }
    }
    gone?.let { place ->
        ConfirmDialog(
            title = stringResource(R.string.recents_gone),
            body = "${places.name(place.locationId)}/${place.path}",
            confirm = stringResource(R.string.recents_remove),
            onDismiss = { gone = null },
        ) { forget(place) }
    }
}

private fun LazyListScope.group(
    @StringRes title: Int,
    all: List<RecentPlace>,
    row: @Composable LazyItemScope.(RecentPlace) -> Unit,
) {
    if (all.isEmpty()) return
    item("title-$title") { SectionTitle(title) }
    items(all, key = { "${it.isFolder}/${it.locationId}/${it.path}" }, itemContent = row)
}

/** A row that a swipe takes out of the list. A long press says the same in words, and a screen reader does too. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun LazyItemScope.Removable(
    @StringRes words: Int,
    onFolder: (() -> Unit)?,
    onRemove: () -> Unit,
    row: @Composable (onMenu: () -> Unit) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    val swipe = rememberSwipeToDismissBoxState()
    val scope = rememberCoroutineScope()
    val remove = stringResource(words)
    SwipeToDismissBox(
        swipe,
        backgroundContent = {
            val start = swipe.dismissDirection == SwipeToDismissBoxValue.StartToEnd
            if (swipe.dismissDirection == SwipeToDismissBoxValue.Settled) return@SwipeToDismissBox
            Box(
                Modifier
                    .fillMaxSize()
                    .background(MaterialTheme.colorScheme.surfaceContainerHighest)
                    .padding(horizontal = 24.dp),
                if (start) Alignment.CenterStart else Alignment.CenterEnd,
            ) { Symbol(R.drawable.ic_close) }
        },
        modifier =
            Modifier.animateItem().semantics {
                customActions =
                    listOf(
                        CustomAccessibilityAction(remove) {
                            onRemove()
                            true
                        },
                    )
            },
        onDismiss = {
            onRemove()
            // Were it still listed, it would be a gap.
            scope.launch { swipe.reset() }
        },
    ) {
        Box {
            row { menu = true }
            DropdownMenu(menu, { menu = false }) {
                if (onFolder != null) {
                    MenuItem(R.string.show_in_folder, R.drawable.ic_folder_open) {
                        menu = false
                        onFolder()
                    }
                }
                MenuItem(words, R.drawable.ic_close) {
                    menu = false
                    onRemove()
                }
            }
        }
    }
}

/** The most files and folders that Settings can keep, together. */
private const val LIMIT = 150u
