package com.roadwaffle.ferry.ui.browse

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Carried
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.runtime.carrying
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.connections.SignInAgain
import com.roadwaffle.ferry.ui.drive.DriveSignInHere
import com.roadwaffle.ferry.ui.drive.LeftOut
import com.roadwaffle.ferry.ui.drive.driveWords
import com.roadwaffle.ferry.ui.drive.isDrivePage
import com.roadwaffle.ferry.ui.drive.withContent
import com.roadwaffle.ferry.ui.git.RepositoryBar
import com.roadwaffle.ferry.ui.git.rememberGitHere
import com.roadwaffle.ferry.ui.syncs.color
import com.roadwaffle.ferry.ui.syncs.icon
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.vaults.VaultHere
import com.roadwaffle.ferry.ui.vaults.VaultSigns
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.ui.wide.Card
import com.roadwaffle.ferry.ui.wide.Carrying
import com.roadwaffle.ferry.ui.wide.DropPlan
import com.roadwaffle.ferry.ui.wide.DropSpot
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalDrops
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.carried
import com.roadwaffle.ferry.ui.wide.carry
import com.roadwaffle.ferry.ui.wide.nameOf
import com.roadwaffle.ferry.ui.wide.otherFolder
import com.roadwaffle.ferry.ui.wide.takesDrops
import com.roadwaffle.ferry.ui.wide.takesFiles
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemMark
import uniffi.ferry_ffi.RepoMark

/** One folder and what can be done in it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onBack: () -> Unit,
    onOpen: (Long, String) -> Unit,
    onSync: (String) -> Unit,
    onSearch: () -> Unit,
    onSyncScreen: (Long) -> Unit,
    onUnlock: () -> Unit,
    onView: (Long, String) -> Unit,
    onDriveAccount: (Long) -> Unit,
    onRepository: (Long) -> Unit,
    onGone: () -> Unit,
) {
    val model = viewModel { FolderModel(ferry.core, ferry.events, locationId, path) }
    val state by model.state.collectAsStateWithLifecycle()
    val git by rememberGitHere(ferry, locationId, path).state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val location = places.location(locationId)
    // One that was added a moment ago may not be in the list yet, so the list is read again before leaving.
    LaunchedEffect(places.loaded, location == null) {
        if (location != null || !places.loaded) return@LaunchedEffect
        ferry.places.reload()
        val now = ferry.places.state.value
        if (now.location(locationId) == null) onGone()
    }
    val onlyShares = path.isEmpty() && location != null && places.isShareTop(location)
    // A damaged file is never read (SPEC §10.4): tapping it says what it is.
    var damaged by remember { mutableStateOf(false) }
    val opener = rememberFileOpener(ferry, onView)
    val open = { item: BrowseItem -> if (item.isDamaged) damaged = true else opener(item) }
    val share = rememberSharer(ferry)
    val resources = LocalResources.current

    /** The paths that are ticked; `null` while nothing is being selected. */
    var selected by rememberSaveable(stateSaver = listSaver({ it.orEmpty().toList() }, { it.toSet() })) {
        mutableStateOf<Set<String>?>(null)
    }
    var acts by remember { mutableStateOf<Act?>(null) }
    var menu by remember { mutableStateOf(false) }
    var makes by remember { mutableStateOf(false) }

    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    val drops = LocalDrops.current
    val here = Place.Folder(locationId, path)
    // Where the other pane is, when files can go there from here.
    val across = otherFolder()?.takeIf { it != here && places.takesFiles(it) }
    val acrossName = across?.let(places::nameOf)

    fun carry(
        kind: ActKind,
        paths: List<String>,
    ) {
        val to = across ?: return
        if (paths.isEmpty()) return
        // A folder is not put into itself.
        val plan = DropPlan.of(Selection(locationId, paths), to) ?: return
        model.trying {
            ferry.transfers.carry(plan.copy(moves = kind == ActKind.MOVE), to)
            selected = null
        }
    }

    /** What is ticked and can be copied; with [moving], only when all of it can be moved. */
    fun ticked(moving: Boolean): List<String> {
        val items = places.withContent(state.items.filter { it.path in selected.orEmpty() })
        val fits = items.all { it.isCarried && !(moving && it.readOnly) }
        return if (fits) items.map { it.path } else emptyList()
    }
    val list = rememberLazyListState()
    val rows by rememberUpdatedState(state.items)
    val base by rememberUpdatedState(here.takeIf(places::takesFiles))
    val goOn by rememberUpdatedState(onOpen)
    val spot =
        remember(list, area) {
            DropSpot(
                area,
                list,
                base = { base },
                row = { key ->
                    rows
                        .firstOrNull { it.path == key && it.kind == ItemKind.FOLDER && it.source == null }
                        ?.let { Place.Folder(it.locationId, it.path) }
                },
                open = { goOn(it.locationId, it.path) },
            )
        }

    Scaffold(
        topBar = {
            val picked = selected
            if (picked != null) {
                val items = state.items.filter { it.path in picked }
                val content = places.withContent(items)
                SelectionBar(
                    items,
                    content,
                    onClose = { selected = null },
                    onAll = { selected = state.items.map { it.path }.toSet() },
                    onShare = share,
                    across = acrossName,
                    onAcross = { kind -> carry(kind, ticked(moving = kind == ActKind.MOVE)) },
                ) { kind ->
                    val paths = if (kind == ActKind.DELETE) picked.toList() else content.map { it.path }
                    acts = Act(kind, Selection(locationId, paths))
                }
                return@Scaffold
            }
            TopAppBar(
                title = {
                    Text(
                        if (path.isEmpty()) places.name(locationId) else lastName(path),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    SymbolButton(R.drawable.ic_search, R.string.search, onClick = onSearch)
                    if (!onlyShares) {
                        SymbolButton(R.drawable.ic_create_new_folder, R.string.folder_new) { makes = true }
                    }
                    SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                    DropdownMenu(menu, { menu = false }) {
                        if (!onlyShares) {
                            MenuItem(R.string.folder_sync, R.drawable.ic_sync) {
                                menu = false
                                onSync(path)
                            }
                        }
                        MenuItem(
                            if (state.showHidden) R.string.folder_hide_hidden else R.string.folder_show_hidden,
                            if (state.showHidden) R.drawable.ic_visibility_off else R.drawable.ic_visibility,
                        ) {
                            menu = false
                            model.setShowHidden(!state.showHidden)
                        }
                        if (!onlyShares && state.items.isNotEmpty()) {
                            MenuItem(R.string.select, R.drawable.ic_select_all) {
                                menu = false
                                selected = emptySet()
                            }
                        }
                        MenuItem(R.string.refresh, R.drawable.ic_refresh) {
                            menu = false
                            model.refresh()
                        }
                        MenuItem(
                            if (shell.two) R.string.pane_one else R.string.pane_two,
                            if (shell.two) R.drawable.ic_splitscreen_one else R.drawable.ic_splitscreen_side,
                        ) {
                            menu = false
                            if (shell.two) shell.other(area)?.let(shell::close) else shell.openOther(area)
                        }
                        if (!onlyShares) state.view?.let { SortItems(it.sort, model::setSort) }
                    }
                },
            )
        },
    ) { padding ->
        PullToRefreshBox(state.refreshing && state.loaded, model::refresh, Modifier.padding(padding).fillMaxSize()) {
            val lands = drops.over?.takeIf { it.first == area && !drops.overRow } != null
            LazyColumn(
                Modifier
                    .fillMaxSize()
                    .takesDrops(spot)
                    .then(if (lands) Modifier.border(2.dp, MaterialTheme.colorScheme.primary) else Modifier)
                    .testTag("folder"),
                list,
            ) {
                // Compose holds on to the first item it can see. This one is always there, so what is read later than
                // the files, such as a repository's bar, comes in below it and in sight (SPEC §27, 2026-12-29).
                item(key = "top") { Spacer(Modifier.height(1.dp)) }
                item(key = "git") { RepositoryBar(ferry, git.value, locationId, path, onRepository) }
                val locked = state.problem?.code?.startsWith("vault.locked") == true
                state.problem?.let { problem ->
                    item {
                        ProblemRow(places.driveWords(locationId, problem))
                        SignInAgain(ferry, locationId)
                        if (locked) {
                            Button(onUnlock, Modifier.padding(horizontal = 16.dp).testTag("unlock")) {
                                Text(stringResource(R.string.vault_unlock))
                            }
                        }
                    }
                }
                state.problem?.let { item(key = "drive") { DriveSignInHere(places, locationId, it, onDriveAccount) } }
                VaultSigns.of(state.items)?.let { signs -> item(key = "vault") { VaultHere(signs, onUnlock) } }
                syncs.carrying(places, locationId, path).firstOrNull()?.sync?.let { sync ->
                    item(key = "sync") {
                        val status = syncs.status(sync)
                        Row(
                            title = sync.sync.settings.name,
                            icon = status.icon(),
                            tint = status.color(),
                            detail = stringResource(status.title()),
                            onClick = { onSyncScreen(sync.sync.id) },
                        )
                    }
                }
                if (onlyShares && state.items.isNotEmpty()) item { Note(stringResource(R.string.folder_shares_only)) }
                selected?.let { picked ->
                    item(key = "left-out") { LeftOut(places, state.items.filter { it.path in picked }) }
                }
                items(state.items, key = { it.path }) { item ->
                    ItemRow(
                        item,
                        onPage = if (isDrivePage(places, item)) ({ open(item) }) else null,
                        git.value?.mark(item.name),
                        model,
                        onClick = {
                            val picked = selected
                            if (picked != null) {
                                selected = if (item.path in picked) picked - item.path else picked + item.path
                            } else if (item.kind == ItemKind.FOLDER) {
                                item.opensFrom.let { onOpen(it.locationId, it.path) }
                            } else {
                                open(item)
                            }
                        },
                        onSync = { onSync(item.path) },
                        carried = syncs.carrying(places, locationId, item.path),
                        onRun = { ferry.syncs.run(it) },
                        ticked = selected?.let { item.path in it },
                        onShare = { share(listOf(item)) },
                        onOpenSource =
                            item.source?.let { from ->
                                {
                                    if (item.kind == ItemKind.FOLDER) onOpen(from.locationId, from.path) else open(item)
                                }
                            },
                        sourceName = item.source?.let { places.name(it.locationId) }.orEmpty(),
                        onAct = { acts = Act(it, Selection(locationId, listOf(item.path))) },
                        across =
                            acrossName?.takeIf {
                                DropPlan.of(Selection(locationId, listOf(item.path)), across) !=
                                    null
                            },
                        onAcross = { carry(it, listOf(item.path)) },
                        onOther =
                            if (item.kind == ItemKind.FOLDER) {
                                { item.opensFrom.let { shell.openOther(area, Place.Folder(it.locationId, it.path)) } }
                            } else if (!item.isDamaged && Viewer.of(item.path) != null) {
                                {
                                    val from = item.opensFrom
                                    // With one pane the file is shown beside the list it is in. The other pane,
                                    // when there is one, stays in its folder and shows the file over it.
                                    shell.openOther(
                                        area,
                                        if (shell.two) null else here,
                                        ViewerRoute(from.locationId, from.path),
                                    )
                                }
                            } else {
                                null
                            },
                        modifier =
                            Modifier
                                .then(
                                    if (drops.overRow &&
                                        drops.over == area to Place.Folder(item.locationId, item.path)
                                    ) {
                                        Modifier.background(MaterialTheme.colorScheme.primaryContainer)
                                    } else {
                                        Modifier
                                    },
                                ),
                        onCarry = {
                            val picked = selected
                            val paths =
                                if (picked != null &&
                                    item.path in picked
                                ) {
                                    ticked(moving = false)
                                } else {
                                    listOf(item.path)
                                }
                            when {
                                paths.isEmpty() || !item.isCarried -> {
                                    null
                                }

                                paths.size == 1 -> {
                                    Carrying(Selection(locationId, paths), lastName(paths.single()))
                                }

                                else -> {
                                    Carrying(
                                        Selection(locationId, paths),
                                        resources.getString(R.string.select_count, paths.size),
                                    )
                                }
                            }
                        },
                    )
                }
            }
            if (!state.loaded) {
                Waiting()
            } else if (state.items.isEmpty() && state.problem == null && !state.refreshing) {
                val kind =
                    stringResource(
                        R.string.folder_empty_kind,
                    ).takeUnless { places.keepsEmptyFolders(locationId) }
                EmptyState(R.drawable.ic_folder_open, stringResource(R.string.folder_empty), kind)
            }
        }
    }
    BackHandler(selected != null) { selected = null }
    OnKey(Key.COPY_OVER, across != null && selected != null) { carry(ActKind.COPY, ticked(moving = false)) }
    OnKey(Key.MOVE_OVER, across != null && selected != null) { carry(ActKind.MOVE, ticked(moving = true)) }
    OnKey(Key.SEARCH, work = onSearch)
    OnKey(Key.NEW_FOLDER, !onlyShares) { makes = true }
    OnKey(Key.HIDDEN) { model.setShowHidden(!state.showHidden) }
    OnKey(Key.SYNC) { syncs.carrying(places, locationId, path).firstOrNull()?.let { ferry.syncs.run(it.sync.sync.id) } }
    if (damaged) {
        AlertDialog(
            onDismissRequest = { damaged = false },
            confirmButton = { TextButton({ damaged = false }) { Text(stringResource(R.string.ok)) } },
            title = {
                AwayFromFold()
                Text(stringResource(R.string.error_damaged))
            },
            text = { Text(stringResource(R.string.error_damaged_advice)) },
        )
    }
    acts?.let { act ->
        ActOn(ferry, act, onDismiss = { acts = null }) {
            acts = null
            selected = null
        }
    }
    if (makes) {
        NameDialog(
            stringResource(R.string.folder_new_title),
            stringResource(R.string.folder_new),
            onDismiss = { makes = false },
            onName = { name ->
                model.newFolder(name) { made ->
                    // It would be in no list until something is in it, so it is opened to be filled.
                    if (!places.keepsEmptyFolders(locationId)) onOpen(locationId, made)
                }
            },
        )
    }
    ProblemDialog(state.failed, model::failureSeen)
}

/** Never by colour alone: the mark is a word in the row. */
@StringRes
private fun RepoMark.words(): Int =
    when (this) {
        RepoMark.CHANGED -> R.string.git_mark_changed
        RepoMark.NEW -> R.string.git_mark_new
        RepoMark.CONFLICTED -> R.string.mark_conflict
    }

@Composable
private fun MenuItem(
    @StringRes words: Int,
    @DrawableRes icon: Int,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
    DropdownMenuItem(
        text = { Text(stringResource(words), color = color) },
        onClick = onClick,
        leadingIcon = { Symbol(icon, tint = color) },
    )
}

@Composable
private fun CarryItem(
    @StringRes words: Int,
    to: String,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
) = DropdownMenuItem(
    text = { Text(stringResource(words, to), maxLines = 1, overflow = TextOverflow.Ellipsis) },
    onClick = onClick,
    leadingIcon = { Symbol(icon) },
)

@Composable
private fun ItemRow(
    item: BrowseItem,
    /** For a Google document or a Drive shortcut: opens it in the browser. */
    onPage: (() -> Unit)?,
    git: RepoMark?,
    model: FolderModel,
    onClick: () -> Unit,
    onSync: () -> Unit,
    carried: List<Carried>,
    onRun: (Long) -> Unit,
    ticked: Boolean?,
    onShare: () -> Unit,
    /** For something that is not here: opens it from where it is. */
    onOpenSource: (() -> Unit)?,
    sourceName: String,
    onAct: (ActKind) -> Unit,
    /** The folder of the other pane, when this can go there. */
    across: String?,
    onAcross: (ActKind) -> Unit,
    /** Shows it in the other pane, which is made when there is none. */
    onOther: (() -> Unit)?,
    onCarry: () -> Carrying?,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    var renames by remember { mutableStateOf(false) }
    Row(
        title = item.name,
        icon = item.icon(),
        modifier =
            modifier.carried(item.isCarried && onPage == null) {
                onCarry()?.also { menu = false }
            },
        detail = listOfNotNull(git?.let { stringResource(it.words()) }, itemDetail(context, item)).joinToString(" · "),
        tint =
            if (item.kind == ItemKind.FOLDER) {
                MaterialTheme.colorScheme.primary
            } else {
                MaterialTheme.colorScheme.onSurfaceVariant
            },
        onLongClick = { if (ticked == null) menu = true },
        onClick = onClick,
        trailing = {
            // The menu hangs from its button, not from the row.
            if (ticked != null) {
                Checkbox(ticked, onCheckedChange = null)
                return@Row
            }
            Box {
                SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                DropdownMenu(menu, { menu = false }) {
                    val leaves = carried.firstOrNull { it.path.isNotEmpty() }
                    if (onOpenSource != null) {
                        // Not here, so there is nothing to rename, move or delete (SPEC §17.3).
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.folder_open_from, sourceName)) },
                            onClick = {
                                menu = false
                                onOpenSource()
                            },
                            leadingIcon = { Symbol(R.drawable.ic_folder_open) },
                        )
                        if (leaves != null) {
                            MenuItem(R.string.skipped_again, R.drawable.ic_visibility) {
                                menu = false
                                model.syncAgain(item, leaves)
                            }
                        }
                        return@DropdownMenu
                    }
                    if (onOther != null) {
                        MenuItem(R.string.pane_open_other, R.drawable.ic_splitscreen_side) {
                            menu = false
                            onOther()
                        }
                    }
                    if (item.kind == ItemKind.FOLDER) {
                        val by = carried.firstOrNull()
                        if (by == null) {
                            MenuItem(R.string.folder_sync, R.drawable.ic_sync) {
                                menu = false
                                onSync()
                            }
                        } else {
                            MenuItem(R.string.sync_now, R.drawable.ic_sync) {
                                menu = false
                                onRun(by.sync.sync.id)
                            }
                        }
                    }
                    if (onPage != null) {
                        MenuItem(R.string.drive_open_browser, R.drawable.ic_open_in_new) {
                            menu = false
                            onPage()
                        }
                    }
                    if (leaves != null && !item.isFerryInternal && onPage == null) {
                        val out = item.mark == ItemMark.SKIPPED || item.mark == ItemMark.KEPT_NOT_SYNCING
                        MenuItem(
                            if (out) R.string.skipped_again else R.string.folder_dont_sync,
                            if (out) R.drawable.ic_visibility else R.drawable.ic_visibility_off,
                        ) {
                            menu = false
                            if (out) model.syncAgain(item, leaves) else model.dontSync(item, leaves)
                        }
                    }
                    MenuItem(
                        if (item.isFavourite) R.string.folder_unfavorite else R.string.folder_favorite,
                        if (item.isFavourite) R.drawable.ic_star_filled else R.drawable.ic_star,
                    ) {
                        menu = false
                        model.setFavorite(item, !item.isFavourite)
                    }
                    if (item.isReadable && item.kind == ItemKind.FILE) {
                        MenuItem(R.string.share, R.drawable.ic_share) {
                            menu = false
                            onShare()
                        }
                    }
                    if (across != null && item.isCarried && onPage == null) {
                        CarryItem(R.string.pane_copy_to, across, R.drawable.ic_content_copy) {
                            menu = false
                            onAcross(ActKind.COPY)
                        }
                        if (!item.readOnly) {
                            CarryItem(R.string.pane_move_to, across, R.drawable.ic_drive_file_move) {
                                menu = false
                                onAcross(ActKind.MOVE)
                            }
                        }
                    }
                    if (item.isReadable && !item.isShare && onPage == null) {
                        MenuItem(R.string.copy_to, R.drawable.ic_content_copy) {
                            menu = false
                            onAct(ActKind.COPY)
                        }
                    }
                    if (!item.isShare && !item.readOnly) {
                        if (item.isReadable && onPage == null) {
                            MenuItem(R.string.move_to, R.drawable.ic_drive_file_move) {
                                menu = false
                                onAct(ActKind.MOVE)
                            }
                        }
                        MenuItem(R.string.rename, R.drawable.ic_edit) {
                            menu = false
                            renames = true
                        }
                        MenuItem(R.string.delete, R.drawable.ic_delete, destructive = true) {
                            menu = false
                            onAct(ActKind.DELETE)
                        }
                    }
                }
            }
        },
    )
    if (renames) {
        NameDialog(
            stringResource(R.string.rename),
            stringResource(R.string.rename),
            item.name,
            onDismiss = { renames = false },
        ) { model.rename(item, it) }
    }
}

/** A file cut short in a vault is not whole, and nothing that would read it is offered: rename and delete only. */
internal val BrowseItem.isReadable: Boolean get() = !isDamaged

/** Whether it can be taken somewhere: not a whole share, and not what is not on this device. */
internal val BrowseItem.isCarried: Boolean get() = isReadable && !isShare && source == null && !isFerryInternal

/** What is done to a selection. */
private enum class ActKind { COPY, MOVE, DELETE }

private data class Act(
    val kind: ActKind,
    val on: Selection,
)

@Composable
private fun ActOn(
    ferry: Ferry,
    act: Act,
    onDismiss: () -> Unit,
    onDone: () -> Unit,
) {
    if (act.kind == ActKind.DELETE) {
        DeleteDialog(ferry, act.on, onDismiss, onDone)
        return
    }
    val moves = act.kind == ActKind.MOVE
    var problem by remember { mutableStateOf<Problem?>(null) }
    // Over the whole screen, the folder's own bar included.
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        // A dialog has a window of its own, whose clock and signs would stay white on a light screen.
        val view = LocalView.current
        val light = !isSystemInDarkTheme()
        SideEffect {
            (view.parent as? DialogWindowProvider)?.window?.let {
                WindowCompat.getInsetsController(it, view).apply {
                    isAppearanceLightStatusBars = light
                    isAppearanceLightNavigationBars = light
                }
            }
        }
        Card(shown = true, onDismiss) {
            ChooseDestination(
                ferry,
                title = stringResource(if (moves) R.string.move_to else R.string.copy_to),
                confirm = stringResource(if (moves) R.string.move_here else R.string.copy_here),
                onCancel = onDismiss,
            ) { location, folder ->
                try {
                    if (moves) {
                        ferry.transfers.move(
                            act.on,
                            location,
                            folder,
                        )
                    } else {
                        ferry.transfers.copy(act.on, location, folder)
                    }
                    onDone()
                } catch (error: Exception) {
                    problem = error.problem()
                }
            }
        }
        ProblemDialog(problem, { problem = null })
    }
}

/** Copy or Move. With a folder in the other pane it asks which: there, or somewhere else. */
@Composable
private fun CarryButton(
    @DrawableRes icon: Int,
    @StringRes elsewhere: Int,
    @StringRes there: Int,
    across: String?,
    onChoose: (across: Boolean) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    Box {
        SymbolButton(icon, elsewhere) { if (across == null) onChoose(false) else menu = true }
        if (across != null) {
            DropdownMenu(menu, { menu = false }) {
                CarryItem(there, across, icon) {
                    menu = false
                    onChoose(true)
                }
                MenuItem(elsewhere, R.drawable.ic_folder_open) {
                    menu = false
                    onChoose(false)
                }
            }
        }
    }
}

/** What takes the title's place while things are being ticked. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SelectionBar(
    picked: List<BrowseItem>,
    /** Those of them that can be copied, moved and shared. */
    content: List<BrowseItem>,
    onClose: () -> Unit,
    onAll: () -> Unit,
    onShare: (List<BrowseItem>) -> Unit,
    /** The folder of the other pane, when there is one to copy to. */
    across: String?,
    onAcross: (ActKind) -> Unit,
    onAct: (ActKind) -> Unit,
) = TopAppBar(
    title = { Text(stringResource(R.string.select_count, picked.size)) },
    navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.cancel, onClick = onClose) },
    actions = {
        SymbolButton(R.drawable.ic_select_all, R.string.select_all, onClick = onAll)
        if (picked.isNotEmpty()) {
            // What is not on this device is neither copied nor changed from here.
            val here = picked.none { it.source != null }
            val writable = here && picked.none { it.readOnly }
            val readable = content.isNotEmpty() && content.all { it.isReadable }
            if (readable && content.all { it.kind == ItemKind.FILE }) {
                SymbolButton(R.drawable.ic_share, R.string.share) { onShare(content) }
            }
            val carried = here && readable && content.all { it.isCarried }
            if (here && readable) {
                CarryButton(
                    R.drawable.ic_content_copy,
                    R.string.copy_to,
                    R.string.pane_copy_to,
                    across?.takeIf { carried },
                ) {
                    if (it) onAcross(ActKind.COPY) else onAct(ActKind.COPY)
                }
            }
            if (writable) {
                if (readable) {
                    CarryButton(
                        R.drawable.ic_drive_file_move,
                        R.string.move_to,
                        R.string.pane_move_to,
                        across?.takeIf { carried },
                    ) { if (it) onAcross(ActKind.MOVE) else onAct(ActKind.MOVE) }
                }
                SymbolButton(R.drawable.ic_delete, R.string.delete) { onAct(ActKind.DELETE) }
            }
        }
    },
)

private fun itemDetail(
    context: Context,
    item: BrowseItem,
): String {
    val parts = mutableListOf<String>()
    when {
        item.isShare -> parts += context.getString(R.string.folder_share)
        item.isDamaged -> parts += context.getString(R.string.folder_damaged)
        item.kind == ItemKind.FOLDER -> Unit
        else -> item.size?.let { parts += bytes(context, it) }
    }
    item.modifiedMs?.takeIf { it > 0 && !item.isShare }?.let { parts += date(context, it) }
    item.mark?.words()?.let { parts += context.getString(it) }
    return parts.joinToString(" · ").ifEmpty { context.getString(R.string.folder_kind) }
}

/** Synced says nothing: only what is not yet as it should be is worth a word in every row. */
@StringRes
private fun ItemMark.words(): Int? =
    when (this) {
        ItemMark.WAITING_TO_UPLOAD -> R.string.mark_waiting_up
        ItemMark.WAITING_TO_DOWNLOAD -> R.string.mark_waiting_down
        ItemMark.CONFLICT -> R.string.mark_conflict
        ItemMark.NOT_ON_THIS_DEVICE -> R.string.mark_not_here
        ItemMark.SKIPPED, ItemMark.KEPT_NOT_SYNCING -> R.string.mark_skipped
        else -> null
    }

@DrawableRes
fun BrowseItem.icon(): Int =
    if (isShare) {
        R.drawable.ic_folder_shared
    } else if (kind == ItemKind.FOLDER) {
        R.drawable.ic_folder
    } else {
        when (extension.lowercase()) {
            "jpg", "jpeg", "png", "gif", "heic", "webp", "avif", "bmp", "tiff", "svg" -> {
                R.drawable.ic_image
            }

            "mp4", "mov", "mkv", "avi", "webm", "m4v" -> {
                R.drawable.ic_movie
            }

            "mp3", "m4a", "flac", "wav", "ogg", "opus", "aac" -> {
                R.drawable.ic_music_note
            }

            "zip", "tar", "gz", "7z", "rar", "xz", "zst" -> {
                R.drawable.ic_folder_zip
            }

            "rs", "kt", "swift", "py", "js", "ts", "c", "h", "java", "sh", "json", "toml", "yaml", "yml" -> {
                R.drawable.ic_code
            }

            "txt", "md", "pdf", "doc", "docx", "odt", "rtf" -> {
                R.drawable.ic_description
            }

            else -> {
                R.drawable.ic_draft
            }
        }
    }
