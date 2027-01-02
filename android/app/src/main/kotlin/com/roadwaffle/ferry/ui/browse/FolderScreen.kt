package com.roadwaffle.ferry.ui.browse

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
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
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalDensity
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
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.runtime.carrying
import com.roadwaffle.ferry.runtime.holds
import com.roadwaffle.ferry.runtime.startsIn
import com.roadwaffle.ferry.ui.FolderRoute
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.FileNameDialog
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.newFolderNaming
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.renaming
import com.roadwaffle.ferry.ui.connections.CheckCertificate
import com.roadwaffle.ferry.ui.connections.OpenTailscale
import com.roadwaffle.ferry.ui.connections.SignInAgain
import com.roadwaffle.ferry.ui.connections.TAILSCALE_OFF
import com.roadwaffle.ferry.ui.drive.DriveSignInHere
import com.roadwaffle.ferry.ui.drive.LeftOut
import com.roadwaffle.ferry.ui.drive.driveWords
import com.roadwaffle.ferry.ui.drive.isDrivePage
import com.roadwaffle.ferry.ui.drive.withContent
import com.roadwaffle.ferry.ui.editor.KeptInVault
import com.roadwaffle.ferry.ui.git.RepositoryBar
import com.roadwaffle.ferry.ui.git.rememberGitHere
import com.roadwaffle.ferry.ui.places.RemovalDialog
import com.roadwaffle.ferry.ui.syncs.QuickSyncItems
import com.roadwaffle.ferry.ui.syncs.color
import com.roadwaffle.ferry.ui.syncs.icon
import com.roadwaffle.ferry.ui.syncs.rememberSyncsStarter
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.transfers.Placing
import com.roadwaffle.ferry.ui.vaults.VaultHere
import com.roadwaffle.ferry.ui.vaults.VaultSigns
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.viewers.slidesOf
import com.roadwaffle.ferry.ui.wide.Card
import com.roadwaffle.ferry.ui.wide.Carrying
import com.roadwaffle.ferry.ui.wide.DropPlan
import com.roadwaffle.ferry.ui.wide.DropSpot
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalDrops
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.carry
import com.roadwaffle.ferry.ui.wide.nameOf
import com.roadwaffle.ferry.ui.wide.otherFolder
import com.roadwaffle.ferry.ui.wide.takesDrops
import com.roadwaffle.ferry.ui.wide.takesFiles
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LockReason
import uniffi.ferry_ffi.RepoMark
import uniffi.ferry_ffi.ViewKind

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
    onMirror: (String) -> Unit,
    /** With whether hidden files are shown. */
    onSearch: (Boolean) -> Unit,
    onSyncScreen: (Long) -> Unit,
    /** With a folder: that one is synced once the vault is open. */
    onUnlock: (String?) -> Unit,
    onView: (Long, String) -> Unit,
    onDriveAccount: (Long) -> Unit,
    onRepository: (Long) -> Unit,
    onGone: () -> Unit,
) {
    val model = viewModel { FolderModel(ferry.core, ferry.events, locationId, path) }
    val state by model.state.collectAsStateWithLifecycle()
    val git by rememberGitHere(ferry, locationId, path).state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val withNetwork = rememberLocalNetwork()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val location = places.location(locationId)
    // One that was added a moment ago may not be in the list yet, so the list is read again before leaving.
    LaunchedEffect(places.loaded, location == null) {
        if (location != null || !places.loaded) return@LaunchedEffect
        ferry.places.reload()
        val now = ferry.places.state.value
        if (now.location(locationId) == null) onGone()
    }
    val navigator = LocalNavigator.current
    val short = isShort()
    val goAbove = { above: String ->
        val to = FolderRoute(locationId, above)
        // It is usually on the way here. A favorite is opened with nothing above it.
        if (!navigator.popBackStack(to, inclusive = false)) navigator.navigate(to)
    }
    val adding = rememberAdding(ferry, model)
    val onlyShares = path.isEmpty() && location != null && places.isShareTop(location)
    // What cannot work here is not offered.
    val takesNew = !onlyShares && state.writable
    val opener = rememberFileOpener(ferry, onView)
    val share = rememberSharer(ferry)
    val resources = LocalResources.current

    /** The paths that are ticked; `null` while nothing is being selected. */
    var selected by rememberSaveable(stateSaver = listSaver({ it.orEmpty().toList() }, { it.toSet() })) {
        mutableStateOf<Set<String>?>(null)
    }
    var acts by remember { mutableStateOf<Act?>(null) }
    var menu by remember { mutableStateOf(false) }
    var makes by remember { mutableStateOf(false) }
    var newFile by remember { mutableStateOf<NewFile?>(null) }
    var info by remember { mutableStateOf<BrowseItem?>(null) }
    var renames by remember { mutableStateOf<BrowseItem?>(null) }
    var removes by remember { mutableStateOf<Removing?>(null) }
    val swiped = remember { SwipedRow() }
    // A damaged file is never read (SPEC §10.4): tapping it says what it is and what can be done.
    val open = { item: BrowseItem ->
        model.unmark()
        if (item.isDamaged) info = item else opener(item)
    }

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
    val list = rememberLazyGridState()
    val tree by model.tree.state.collectAsStateWithLifecycle()
    val rows by rememberUpdatedState(state.items)
    val inTree by rememberUpdatedState(state.view?.view == ViewKind.TREE && !onlyShares)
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
                        .firstOrNull { it.path == key && it.opensInPlace }
                        .let { it ?: if (inTree) tree.folder(key.toString()) else null }
                        ?.let { Place.Folder(it.locationId, it.path) }
                },
                open = { if (inTree) model.tree.open(it.path) else goOn(it.locationId, it.path) },
            )
        }

    val skips by ferry.skips.state.collectAsStateWithLifecycle()
    var skipsSeen by remember { mutableIntStateOf(skips.changes) }
    LaunchedEffect(skips.changes) {
        if (skips.changes != skipsSeen) model.readAgain()
        skipsSeen = skips.changes
    }
    LaunchedEffect(list.isScrollInProgress, selected == null) { swiped.key = null }
    val vaults = remember(places, path) { places.vaultFolders(locationId) }

    // What was shown while its card was out says nothing of the card that is in now.
    val isAway = locationId in places.away
    var wasAway by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(isAway) {
        if (isAway) {
            selected = null
        } else if (wasAway) {
            model.refresh()
        }
        wasAway = isAway
    }

    /** One row, with all that can be done with it. What is [deep] in the tree cannot be ticked. */
    fun shown(
        item: BrowseItem,
        mark: RepoMark?,
        deep: Boolean = false,
    ) = Shown(
        item,
        onPage = if (isDrivePage(places, item)) ({ open(item) }) else null,
        git = mark,
        model = model,
        onClick = {
            val picked = selected
            if (picked != null) {
                selected = if (item.path in picked) picked - item.path else picked + item.path
            } else if (item.kind == ItemKind.FOLDER) {
                model.unmark()
                item.opensFrom.let { onOpen(it.locationId, it.path) }
            } else {
                open(item)
            }
        },
        carried = syncs.carrying(places, locationId, item.path),
        syncItems = { dismiss ->
            QuickSyncItems(
                ferry,
                locationId,
                item.path,
                dismiss,
                withNetwork,
                { onSync(item.path) },
                { onUnlock(item.path) },
                { onMirror(item.path) },
            )
        },
        onSkip = { out ->
            val isFolder = item.kind == ItemKind.FOLDER
            if (out) {
                ferry.skips.start(locationId, item.path, isFolder)
            } else {
                ferry.skips.again(locationId, item.path, isFolder)
            }
        },
        ticked = if (deep) null else selected?.let { item.path in it },
        onShare = { share(listOf(item)) },
        onOpenSource =
            item.source?.let { from ->
                {
                    if (item.kind ==
                        ItemKind.FOLDER
                    ) {
                        onOpen(from.locationId, from.path)
                    } else {
                        open(item)
                    }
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
                {
                    item.opensFrom.let {
                        shell.openOther(
                            area,
                            Place.Folder(it.locationId, it.path),
                        )
                    }
                }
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
            val files =
                (if (deep) listOf(item) else state.items)
                    .filter { it.path in paths && it.kind == ItemKind.FILE }
                    .map { it.path }
            when {
                paths.isEmpty() || !item.isCarried -> {
                    null
                }

                paths.size == 1 -> {
                    Carrying(Selection(locationId, paths), lastName(paths.single()), files)
                }

                else -> {
                    Carrying(
                        Selection(locationId, paths),
                        resources.getString(R.string.select_count, paths.size),
                        files,
                    )
                }
            }
        },
        onInfo = { info = item },
        onSelect = if (deep) null else ({ selected = setOf(item.path) }),
        onDuplicate = { model.trying { ferry.transfers.duplicate(locationId, item.path) } },
        onCompress = {
            model.trying { ferry.transfers.compress(Selection(locationId, listOf(item.path))) }
        },
        onExtract = {
            model.trying { ferry.transfers.extract(ItemPlace(locationId, item.path)) }
        },
        onRename = { renames = item },
        favors = places.mayFavor(locationId, item.path),
        syncing = item.kind == ItemKind.FOLDER && syncs.isRunningOn(places, locationId, item.path),
        vault = item.kind == ItemKind.FOLDER && item.path in vaults,
        marked = item.path == state.marked && selected == null,
    )

    val found = remember { FocusRequester() }

    @Composable
    fun lit(item: BrowseItem): Modifier {
        val held = drops.overRow && drops.over == area to Place.Folder(item.locationId, item.path)
        return when {
            held -> Modifier.background(MaterialTheme.colorScheme.primaryContainer)
            item.path == state.marked && selected == null -> Modifier.marked(found)
            else -> Modifier
        }
    }
    val kind = state.view?.view.takeIf { !onlyShares }
    val isTree = kind == ViewKind.TREE
    val lines = remember(isTree, state.items, tree) { if (isTree) tree.lines(state.items) else emptyList() }
    var focused by remember { mutableStateOf<String?>(null) }
    val slides = rememberSlideshow(ferry)
    // What is wrong, or still to come, is said by the list.
    val isSlideshow =
        !isAway && kind == ViewKind.SLIDESHOW && state.loaded && (state.problem == null || state.isOld) &&
            // One that was looked for and is no slide is shown by a list.
            (state.marked == null || slidesOf(state.items).any { it.path == state.marked })
    Seeks(model, state.notThere)
    if (!isSlideshow) {
        val keys =
            remember(isTree, state.items, lines) { if (isTree) lines.map { it.key } else state.items.map { it.path } }
        BringsIntoSight(list, state.sight, keys) { found.requestFocus() }
    }
    val full = isSlideshow && slides.full

    Scaffold(
        topBar = {
            if (full) return@Scaffold
            val picked = selected
            if (picked != null) {
                val items = state.items.filter { it.path in picked }
                val content = places.withContent(items)
                SelectionBar(
                    items,
                    content,
                    onClose = { selected = null },
                    isAll = items.size == state.items.size,
                    onAll = { all -> selected = if (all) state.items.map { it.path }.toSet() else emptySet() },
                    one = { dismiss ->
                        items.singleOrNull()?.takeIf { it.source == null }?.let { item ->
                            OneItems(shown(item, null), dismiss) { selected = null }
                        }
                    },
                    onShare = share,
                    onCompress =
                        {
                            val paths = content.map { it.path }
                            model.trying {
                                ferry.transfers.compress(Selection(locationId, paths))
                                selected = null
                            }
                        },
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
                    FolderTitle(places, locationId, path, holdsPath = short, goAbove)
                },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    if (isAway) return@TopAppBar
                    SymbolButton(R.drawable.ic_search, R.string.search) { onSearch(state.showHidden) }
                    if (takesNew) {
                        SymbolButton(R.drawable.ic_create_new_folder, R.string.folder_new) { makes = true }
                    }
                    SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                    DropdownMenu(menu, { menu = false }) {
                        if (!onlyShares) {
                            QuickSyncItems(
                                ferry,
                                locationId,
                                path,
                                { menu = false },
                                withNetwork,
                                { onSync(path) },
                                { onUnlock(path) },
                                { onMirror(path) },
                            )
                        }
                        if (takesNew) {
                            AddingItems(adding) { menu = false }
                            for (kind in NewFile.entries) {
                                MenuItem(kind.words, R.drawable.ic_draft) {
                                    menu = false
                                    newFile = kind
                                }
                            }
                        }
                        MenuItem(
                            if (state.showHidden) R.string.folder_hide_hidden else R.string.folder_show_hidden,
                            if (state.showHidden) R.drawable.ic_visibility_off else R.drawable.ic_visibility,
                        ) {
                            menu = false
                            model.setShowHidden(!state.showHidden)
                        }
                        if (!onlyShares && !isSlideshow && state.items.isNotEmpty()) {
                            MenuItem(R.string.select, R.drawable.ic_select_all) {
                                menu = false
                                selected = emptySet()
                            }
                        }
                        MenuItem(R.string.refresh, R.drawable.ic_refresh) {
                            menu = false
                            model.refresh()
                        }
                        PlaceItems(ferry, places, locationId, path, model, { menu = false }) { removes = it }
                        MenuItem(
                            if (shell.two) R.string.pane_one else R.string.pane_two,
                            if (shell.two) R.drawable.ic_splitscreen_one else R.drawable.ic_splitscreen_side,
                        ) {
                            menu = false
                            if (shell.two) shell.other(area)?.let(shell::close) else shell.openOther(area)
                        }
                        if (!onlyShares) {
                            state.view?.let {
                                ViewItems(it, model::setView)
                                SortItems(it.sort, model::setSort)
                            }
                        }
                    }
                },
            )
        },
    ) { padding ->
        if (isAway) {
            return@Scaffold EmptyState(
                places.location(locationId)?.icon(places) ?: R.drawable.ic_sd_card,
                stringResource(R.string.card_away_title, places.name(locationId)),
                stringResource(R.string.card_away_advice),
                Modifier.padding(padding),
            )
        }
        Column(
            Modifier.then(if (full) Modifier.consumeWindowInsets(padding) else Modifier.padding(padding)).fillMaxSize(),
        ) {
            // At the top of a place it would only say the title again.
            if (!full && !short && path.isNotEmpty()) PathBar(places, locationId, path, goAbove)
            state.problem?.takeIf { state.isOld && !full }?.let { problem ->
                OldContents(places.driveWords(locationId, problem), model::refresh) {
                    SignInAgain(ferry, locationId)
                    CheckCertificate(ferry, places.location(locationId)?.connectionId, problem.code) { model.refresh() }
                    if (problem.code == TAILSCALE_OFF) OpenTailscale()
                    DriveSignInHere(places, locationId, problem, onDriveAccount)
                }
            }
            if (isSlideshow) {
                FolderSlideshow(
                    slides,
                    ferry,
                    locationId,
                    state.items,
                    state.sight?.takeIf { it.path == state.marked },
                    onList = { state.view?.let { model.setView(it.copy(view = ViewKind.LIST)) } },
                    onViewer = {
                        model.unmark()
                        onView(locationId, it)
                    },
                    Modifier.fillMaxWidth().weight(1f),
                )
                return@Column
            }
            PullToRefreshBox(
                state.refreshing && state.loaded,
                model::refresh,
                Modifier.fillMaxWidth().weight(1f),
            ) {
                val lands = drops.over?.takeIf { it.first == area && !drops.overRow } != null
                val closed by ferry.vaultFiles.closed.collectAsStateWithLifecycle()
                val view = state.view
                val icons = view != null && kind == ViewKind.ICONS
                // A list is a grid one cell wide: whichever is shown, it scrolls, takes drops and holds its place alike.
                LazyVerticalGrid(
                    if (icons) {
                        GridCells.Adaptive(
                            maxOf(view.iconSize.side + 8.dp, leastCell()),
                        )
                    } else {
                        GridCells.Fixed(1)
                    },
                    Modifier
                        .fillMaxSize()
                        .takesDrops(spot)
                        .alpha(if (state.isOld) OLD else 1f)
                        .then(if (lands) Modifier.border(2.dp, MaterialTheme.colorScheme.primary) else Modifier)
                        .testTag("folder"),
                    list,
                    contentPadding = PaddingValues(horizontal = if (icons) 8.dp else 0.dp),
                ) {
                    // Compose holds on to the first item it can see. This one is always there, so what is read later than
                    // the files, such as a repository's bar, comes in below it and in sight (SPEC §27, 2026-12-29).
                    line(key = "top") { Spacer(Modifier.height(1.dp)) }
                    line(key = "git") { RepositoryBar(ferry, git.value, locationId, path, onRepository) }
                    val locked = state.problem?.code?.startsWith("vault.locked") == true
                    state.problem?.takeUnless { state.isOld }?.let { problem ->
                        line {
                            ProblemRow(places.driveWords(locationId, problem))
                            SignInAgain(ferry, locationId)
                            CheckCertificate(ferry, places.location(locationId)?.connectionId, problem.code) {
                                model.refresh()
                            }
                            if (problem.code == TAILSCALE_OFF) OpenTailscale()
                            if (locked) {
                                closed[locationId]?.let { why ->
                                    Note(
                                        stringResource(
                                            if (why ==
                                                LockReason.IDLE
                                            ) {
                                                R.string.vault_closed_idle
                                            } else {
                                                R.string.vault_closed_file
                                            },
                                        ),
                                    )
                                }
                                KeptInVault(ferry, locationId)
                                Button({ onUnlock(null) }, Modifier.padding(horizontal = 16.dp).testTag("unlock")) {
                                    Text(stringResource(R.string.vault_unlock))
                                }
                            } else {
                                TextButton(model::refresh, Modifier.padding(horizontal = 4.dp)) {
                                    Text(stringResource(R.string.try_again))
                                }
                            }
                        }
                    }
                    state.problem
                        ?.takeUnless {
                            state.isOld
                        }?.let { line(key = "drive") { DriveSignInHere(places, locationId, it, onDriveAccount) } }
                    if (VaultSigns.of(state.items) != null) {
                        val known = places.vaults.firstOrNull { places.holds(it.vault, locationId, path) }
                        line(key = "vault") {
                            VaultHere(state.items, known, { onOpen(it, "") }) { onUnlock(null) }
                        }
                    }
                    syncs.carrying(places, locationId, path).firstOrNull()?.sync?.let { sync ->
                        line(key = "sync") {
                            val status = syncs.status(sync)
                            Row(
                                title = sync.sync.settings.name,
                                icon = status.icon(),
                                // As wide as the pictures of the files below it.
                                leading = {
                                    Box(Modifier.width(40.dp), Alignment.Center) {
                                        Symbol(status.icon(), tint = status.color())
                                    }
                                },
                                detail = stringResource(status.title()),
                                onClick = { onSyncScreen(sync.sync.id) },
                            )
                        }
                    }
                    if (onlyShares &&
                        state.items.isNotEmpty()
                    ) {
                        line { Note(stringResource(R.string.folder_shares_only)) }
                    }
                    if (isTree && state.items.isNotEmpty()) {
                        line(key = "columns") { if (hasColumns()) TreeColumns() }
                    }
                    selected?.let { picked ->
                        val items = state.items.filter { it.path in picked }
                        line(key = "left-out") {
                            LeftOut(places, items)
                            WhyNot(items)
                        }
                    }
                    if (isTree) {
                        treeLines(lines, model.tree) { line ->
                            val item = line.item
                            val deep = line.depth > 0
                            TreeRow(
                                ferry.thumbnails,
                                shown(item, if (deep) line.git else git.value?.mark(item.name), deep),
                                line,
                                selecting = selected != null,
                                onToggle = { model.tree.toggle(item.path) },
                                lit(item).onFocusChanged {
                                    if (it.hasFocus) {
                                        focused = item.path
                                    } else if (focused == item.path) {
                                        focused = null
                                    }
                                },
                            )
                        }
                    } else {
                        items(state.items, key = { it.path }) { item ->
                            val shown = shown(item, git.value?.mark(item.name))
                            val lit = lit(item)
                            if (icons) {
                                ItemCell(
                                    ferry.thumbnails,
                                    shown,
                                    view.iconSize,
                                    location?.kind == LocationKind.DEVICE,
                                    lit,
                                )
                            } else {
                                SwipeRow(item.path, swiped, renameSwipe(shown), awaySwipe(shown)) {
                                    ItemRow(ferry.thumbnails, shown, lit)
                                }
                            }
                        }
                    }
                    if (state.items.isNotEmpty()) line(key = "foot") { FolderFoot(state, onlyShares) }
                }
                if (!state.loaded) {
                    Waiting()
                } else if (state.items.isEmpty() && state.problem == null && !state.refreshing) {
                    NothingHere(
                        state.hidden,
                        onlyShares,
                        places.keepsEmptyFolders(locationId),
                        onAdd = adding.files.takeIf { takesNew },
                        onRetry = model::refresh,
                    )
                }
            }
        }
    }
    BackHandler(selected != null) { selected = null }
    OnKey(Key.COPY_OVER, across != null && selected != null) { carry(ActKind.COPY, ticked(moving = false)) }
    OnKey(Key.MOVE_OVER, across != null && selected != null) { carry(ActKind.MOVE, ticked(moving = true)) }
    OnKey(Key.SEARCH) { onSearch(state.showHidden) }
    OnKey(Key.PASTE, takesNew && !isAway) { adding.paste() }
    OnKey(Key.NEW_FOLDER, takesNew) { makes = true }
    for ((key, view) in VIEW_KEYS) {
        OnKey(key, !onlyShares && state.view != null) {
            selected = null
            state.view?.let { model.setView(it.copy(view = view)) }
        }
    }
    val atFocus = lines.firstOrNull { it.key == focused } as? TreeLine.Item
    OnKey(Key.TREE_OPEN, atFocus?.item?.opensInPlace == true && !atFocus.open) { focused?.let(model.tree::open) }
    OnKey(Key.TREE_CLOSE, atFocus?.open == true) { focused?.let(model.tree::close) }
    OnKey(Key.TREE_CLOSE_ALL, isTree) { model.tree.closeAll() }
    OnKey(Key.NEW_FILE, takesNew) { newFile = NewFile.entries.first() }
    // A slideshow has nothing to tick, as it has no button for it.
    FolderKeys(model, if (isSlideshow) emptyList() else state.items, selected, { selected = it }, { info = it }) {
        acts = Act(ActKind.DELETE, Selection(locationId, it))
    }
    OnKey(Key.REFRESH) { model.refresh() }
    OnKey(Key.HIDDEN) { model.setShowHidden(!state.showHidden) }
    val startSyncs = rememberSyncsStarter(ferry)
    OnKey(Key.SYNC) { startSyncs(syncs.startsIn(places, locationId, path)) }
    acts?.let { act ->
        ActOn(ferry, act, onDismiss = { acts = null }) {
            acts = null
            selected = null
        }
    }
    if (makes) {
        FileNameDialog(newFolderNaming(model.names()), { makes = false }) { name ->
            val made = model.newFolder(name)
            // It would be in no list until something is in it, so it is opened to be filled.
            if (!places.keepsEmptyFolders(locationId)) onOpen(locationId, made)
        }
    }
    renames?.let { item ->
        FileNameDialog(renaming(item.name, model.namesBeside(item)), { renames = null }) {
            model.rename(item, it)
            selected = null
        }
    }
    RemovalDialog(ferry, removes, { removes = null })
    newFile?.let { kind ->
        val untitled = stringResource(R.string.untitled)
        NameDialog(
            stringResource(R.string.file_new_title),
            stringResource(R.string.folder_new_create),
            firstFree(untitled, kind.ending, state.items.map { it.name }.toSet()),
            onDismiss = { newFile = null },
            onName = { name ->
                model.newFile(name) { made ->
                    if (Viewer.of(made)?.isText == true) {
                        navigator.navigate(ViewerRoute(locationId, made, editing = true))
                    }
                }
            },
        )
    }
    info?.let { InfoSheet(ferry, it) { info = null } }
    ProblemDialog(state.failed, model::failureSeen)
}

private val VIEW_KEYS =
    listOf(
        Key.VIEW_LIST to ViewKind.LIST,
        Key.VIEW_ICONS to ViewKind.ICONS,
        Key.VIEW_TREE to ViewKind.TREE,
        Key.VIEW_SLIDESHOW to ViewKind.SLIDESHOW,
    )

/** What is from last time is paler than what is so now. */
private const val OLD = 0.6f

/** An empty folder: why there is nothing, and the one button that helps (SPEC §16.4). */
@Composable
private fun NothingHere(
    hidden: Int,
    onlyShares: Boolean,
    keepsEmptyFolders: Boolean,
    /** Not where nothing can be put. */
    onAdd: (() -> Unit)?,
    onRetry: () -> Unit,
) = if (onlyShares) {
    EmptyState(
        R.drawable.ic_folder_shared,
        stringResource(R.string.folder_no_shares),
        stringResource(if (hidden > 0) R.string.folder_no_shares_hidden else R.string.folder_no_shares_body),
        action = stringResource(R.string.try_again),
        onAction = onRetry,
    )
} else {
    EmptyState(
        Drawing.OPEN_WATER,
        R.drawable.ic_folder_open,
        stringResource(R.string.folder_empty),
        when {
            hidden > 0 -> stringResource(R.string.folder_empty_hidden)
            !keepsEmptyFolders -> stringResource(R.string.folder_empty_kind)
            onAdd != null -> stringResource(R.string.folder_empty_body)
            else -> stringResource(R.string.folder_read_only)
        },
        action = onAdd?.let { stringResource(R.string.folder_add_files) },
        onAction = onAdd ?: {},
    )
}

/** Something as wide as the list, above what is in the folder. */
private fun LazyGridScope.line(
    key: Any? = null,
    content: @Composable () -> Unit,
) = item(key, span = { GridItemSpan(maxLineSpan) }) { Column { content() } }

/** With very large letters a name needs room for a word, so there are fewer cells and wider ones. */
@Composable
private fun leastCell() = if (LocalDensity.current.fontScale >= LARGE_LETTERS) 150.dp else 0.dp

private const val LARGE_LETTERS = 1.5f

/** The files New File offers (SPEC §17.1). */
internal enum class NewFile(
    val words: Int,
    val ending: String,
) {
    TEXT(R.string.file_new_text, "txt"),
    MARKDOWN(R.string.file_new_markdown, "md"),
    HTML(R.string.file_new_html, "html"),
}

/** `Untitled.txt`, or `Untitled 2.txt` when that is taken. */
internal fun firstFree(
    name: String,
    ending: String,
    taken: Set<String>,
): String {
    val lower = taken.map { it.lowercase() }.toSet()
    return generateSequence(1) { it + 1 }
        .map { if (it == 1) "$name.$ending" else "$name $it.$ending" }
        .first { it.lowercase() !in lower }
}

/** What is done to a selection. */
internal enum class ActKind { COPY, MOVE, DELETE }

internal data class Act(
    val kind: ActKind,
    val on: Selection,
)

@Composable
internal fun ActOn(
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
                start = Place.Folder(act.on.locationId, parentPath(act.on.paths.first())),
                what = Placing(act.on, moves),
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
    isAll: Boolean,
    /** Ticks all of them, or none. */
    onAll: (Boolean) -> Unit,
    /** What can be done with a single thing, when only one is ticked. */
    one: @Composable (onDismiss: () -> Unit) -> Unit,
    onShare: (List<BrowseItem>) -> Unit,
    onCompress: () -> Unit,
    /** The folder of the other pane, when there is one to copy to. */
    across: String?,
    onAcross: (ActKind) -> Unit,
    onAct: (ActKind) -> Unit,
) = TopAppBar(
    title = {
        Text(stringResource(R.string.select_count, picked.size), maxLines = 1, overflow = TextOverflow.Ellipsis)
    },
    navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.cancel, onClick = onClose) },
    actions = {
        var more by remember { mutableStateOf(false) }
        var compresses = false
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
                compresses = carried
                SymbolButton(R.drawable.ic_delete, R.string.delete) { onAct(ActKind.DELETE) }
            }
        }
        // Beside more buttons than these, the count would have no room on a phone.
        Box {
            SymbolButton(R.drawable.ic_more_vert, R.string.more) { more = true }
            DropdownMenu(more, { more = false }) {
                MenuItem(if (isAll) R.string.select_none else R.string.select_all, R.drawable.ic_select_all) {
                    more = false
                    onAll(!isAll)
                }
                one { more = false }
                if (compresses) {
                    MenuItem(R.string.compress, R.drawable.ic_folder_zip) {
                        more = false
                        onCompress()
                    }
                }
            }
        }
    },
)
