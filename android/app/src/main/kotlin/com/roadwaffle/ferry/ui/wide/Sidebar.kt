package com.roadwaffle.ferry.ui.wide

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Badge
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.compose.currentBackStackEntryAsState
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.runtime.lockedVault
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.NewSyncRoute
import com.roadwaffle.ferry.ui.NewVaultRoute
import com.roadwaffle.ferry.ui.ReviewRoute
import com.roadwaffle.ferry.ui.SyncList
import com.roadwaffle.ferry.ui.SyncListRoute
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.browse.LocationMenu
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.browse.locationDetail
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.syncs.color
import com.roadwaffle.ferry.ui.syncs.icon
import com.roadwaffle.ferry.ui.transfers.TransferStrip
import com.roadwaffle.ferry.ui.transfers.TransfersButton
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.title
import kotlinx.coroutines.delay
import uniffi.ferry_ffi.FavouritePlace
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RecentPlace
import uniffi.ferry_ffi.SyncOverview

/**
 * The one sidebar of a wide window, with everything in it, in the iPad's order (SPEC §16.1). A row shows
 * what it names beside it, at once and from wherever the person is.
 */
@Composable
fun Sidebar(
    ferry: Ferry,
    modifier: Modifier = Modifier,
) {
    val shell = LocalShell.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val entry by shell.place.controller.currentBackStackEntryAsState()
    val marked = Marked.of(shell.fact(entry)?.place, places.favourites)
    // Asked again when another folder opens; its visit is written down a moment after.
    val recent by produceState(emptyList<RecentPlace>(), places, entry?.id) {
        value = recentFolders(ferry) ?: value
        delay(RECENT_SETTLES_MS)
        value = recentFolders(ferry) ?: value
    }
    Surface(
        modifier.fillMaxHeight().testTag("sidebar"),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(
            Modifier.windowInsetsPadding(
                WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.Start),
            ),
        ) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SymbolButton(R.drawable.ic_dock_to_right, R.string.sidebar_hide) { shell.setSidebar(false) }
                Text(
                    stringResource(R.string.app_name),
                    Modifier.weight(1f).padding(horizontal = 4.dp).semantics { heading() },
                    style = MaterialTheme.typography.titleLarge,
                )
                PanesButton(shell)
                TransfersButton(ferry) { shell.task.navigate(TransfersRoute) }
                SymbolButton(R.drawable.ic_settings, R.string.nav_settings, onClick = shell::openSettings)
            }
            val list = rememberLazyListState()
            val there by rememberUpdatedState(places)
            val lately by rememberUpdatedState(recent)
            val spot =
                remember(list) {
                    DropSpot(null, list, base = { null }, row = { key -> folderOfRow(key.toString(), there, lately) })
                }
            LazyColumn(
                Modifier.weight(1f).takesDrops(spot).testTag("sidebar-rows"),
                list,
                contentPadding = PaddingValues(bottom = 16.dp),
            ) {
                locations(ferry, places, marked)
                favorites(places, marked, shell)
                item(key = "recents") {
                    Heading(null)
                    SidebarRow(
                        stringResource(R.string.nav_recents),
                        R.drawable.ic_history,
                        { shell.show(Place.Recents) },
                        marked = marked.recents,
                    )
                }
                syncRows(ferry, places, syncs, marked, shell)
                recentRows(places, recent, shell)
            }
            TransferStrip(ferry) { shell.task.navigate(TransfersRoute) }
            StatusStrip(
                ferry,
                StripStyle.FOOT,
                Modifier.padding(horizontal = 12.dp, vertical = 8.dp).clip(MaterialTheme.shapes.large),
            )
        }
    }
}

/** The folder a row of the sidebar stands for, which takes what is dropped on it. */
private fun folderOfRow(
    key: String,
    places: PlacesState,
    recent: List<RecentPlace>,
): Place.Folder? {
    val id = key.substringAfter('-').toLongOrNull()
    val folder =
        when {
            key.startsWith("location-") -> {
                places.listed.firstOrNull { it.id == id }?.let { Place.Folder(it.id, "") }
            }

            key.startsWith("favorite-") -> {
                places.favourites
                    .firstOrNull { it.id == id && it.isFolder }
                    ?.let { Place.Folder(it.locationId, it.path) }
            }

            key.startsWith("recent-") -> {
                recent
                    .firstOrNull { key == "recent-${it.locationId}/${it.path}" }
                    ?.let { Place.Folder(it.locationId, it.path) }
            }

            else -> {
                null
            }
        }
    return folder?.takeIf(places::takesFiles)
}

/** Two panes from any place, and back to one. */
@Composable
fun PanesButton(shell: Shell) =
    SymbolButton(
        if (shell.two) R.drawable.ic_splitscreen_one else R.drawable.ic_splitscreen_side,
        if (shell.two) R.string.pane_one else R.string.pane_two,
    ) { if (shell.two) shell.other(shell.active)?.let(shell::close) else shell.openOther(shell.active) }

private suspend fun recentFolders(ferry: Ferry): List<RecentPlace>? =
    runCatching { ferry.core.recents(true, RECENTS) }.getOrNull()

private const val RECENTS = 6u
private const val RECENT_SETTLES_MS = 700L

@Composable
private fun Heading(words: String?) {
    if (words == null) {
        HorizontalDivider(Modifier.padding(horizontal = 24.dp, vertical = 8.dp))
    } else {
        Text(
            words,
            Modifier
                .fillMaxWidth()
                .padding(start = 24.dp, end = 24.dp, top = 16.dp, bottom = 6.dp)
                .semantics { heading() },
            color = MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.titleSmall,
        )
    }
}

private fun LazyListScope.locations(
    ferry: Ferry,
    places: PlacesState,
    marked: Marked,
) {
    item(key = "locations") { Heading(stringResource(R.string.home_locations)) }
    if (places.loaded && !places.storageAllowed) {
        item(key = "allow") {
            val context = LocalContext.current
            SidebarRow(
                stringResource(R.string.home_allow_title),
                R.drawable.ic_smartphone,
                context::openFilesAccess,
                detail = stringResource(R.string.settings_access_off),
                marked = null,
            )
        }
    }
    items(places.listed, key = { "location-${it.id}" }) { location ->
        LocationItem(ferry, places, location, marked.locationId == location.id)
    }
    item(key = "add") {
        val shell = LocalShell.current
        val tint = MaterialTheme.colorScheme.primary
        SidebarRow(
            stringResource(R.string.home_add_location),
            R.drawable.ic_add,
            { shell.task.navigate(AddLocationRoute) },
            tint = tint,
            marked = null,
        )
        SidebarRow(
            stringResource(R.string.vault_new),
            R.drawable.ic_lock,
            { shell.task.navigate(NewVaultRoute) },
            tint = tint,
            marked = null,
        )
    }
}

@Composable
private fun LocationItem(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
    marked: Boolean,
) {
    val shell = LocalShell.current
    val vault = places.vaults.firstOrNull { it.vault.locationId == location.id }
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val repository = repositories.atLocation(location.id)
    var menu by remember { mutableStateOf(false) }
    Box {
        SidebarRow(
            location.name,
            location.icon(places),
            {
                shell.show(Place.Folder(location.id, ""))
                if (vault != null && !vault.unlocked) shell.task.navigate(UnlockVaultRoute(location.id, ""))
            },
            detail =
                when {
                    vault != null -> {
                        stringResource(
                            if (vault.unlocked) R.string.vault_unlocked else R.string.vault_locked,
                        )
                    }

                    repository != null -> {
                        GitWords.place(LocalContext.current, repository, repositories)
                    }

                    else -> {
                        locationDetail(ferry, places, location)
                    }
                },
            tint = MaterialTheme.colorScheme.primary,
            marked = marked,
            onMenu = { menu = true },
        )
        LocationMenu(ferry, location, vault, menu) { menu = false }
    }
}

private fun LazyListScope.favorites(
    places: PlacesState,
    marked: Marked,
    shell: Shell,
) {
    if (!places.loaded) return
    item(key = "favorites") {
        Heading(stringResource(R.string.home_favorites))
        if (places.favourites.isEmpty()) {
            Note(stringResource(R.string.home_favorites_none), Modifier.padding(horizontal = 8.dp))
        }
    }
    items(places.favourites, key = { "favorite-${it.id}" }) { favorite ->
        SidebarRow(
            favorite.name,
            if (favorite.isFolder) R.drawable.ic_star_filled else R.drawable.ic_draft,
            { shell.open(favorite) },
            detail = places.name(favorite.locationId),
            tint = MaterialTheme.colorScheme.tertiary,
            marked = marked.favoriteId == favorite.id,
        )
    }
}

private fun Shell.openFile(
    locationId: Long,
    path: String,
) {
    closeTasks()
    if (plan.sidebar == SidebarPlace.OVER) setSidebar(false)
    place.navigate(ViewerRoute(locationId, path))
}

/** A folder beside the sidebar; a file over it all when Ferry can show it, or else the folder it is in. */
private fun Shell.open(favorite: FavouritePlace) {
    when {
        favorite.isFolder -> show(Place.Folder(favorite.locationId, favorite.path))
        Viewer.of(favorite.path) != null -> openFile(favorite.locationId, favorite.path)
        else -> show(Place.Folder(favorite.locationId, parentPath(favorite.path)))
    }
}

private fun LazyListScope.syncRows(
    ferry: Ferry,
    places: PlacesState,
    syncs: SyncsState,
    marked: Marked,
    shell: Shell,
) {
    item(key = "syncs") {
        val summary = SyncsSummary.of(syncs)
        SidebarRow(
            stringResource(R.string.nav_syncs),
            R.drawable.ic_sync,
            { shell.show(Place.Syncs) },
            detail = if (syncs.loaded) summary.words(LocalContext.current) else null,
            tint =
                if (summary.running > 0) {
                    MaterialTheme.colorScheme.primary
                } else {
                    MaterialTheme.colorScheme.onSurfaceVariant
                },
            marked = marked.syncs,
            trailing = {
                // The words of the row already say it.
                if (summary.badge > 0) Badge(Modifier.clearAndSetSemantics {}) { Text(summary.badge.toString()) }
                if (syncs.syncs.isNotEmpty()) {
                    val turn by animateFloatAsState(if (shell.syncsListed) 0f else -90f, label = "fold")
                    IconButton({ shell.listSyncs(!shell.syncsListed) }) {
                        Symbol(
                            R.drawable.ic_expand_more,
                            Modifier.rotate(turn),
                            stringResource(
                                if (shell.syncsListed) R.string.sidebar_syncs_hide else R.string.sidebar_syncs_list,
                            ),
                        )
                    }
                }
            },
        )
    }
    if (shell.syncsListed) {
        items(syncs.syncs, key = { "sync-${it.sync.id}" }) { sync ->
            SyncItem(ferry, places, syncs, sync, marked.syncId == sync.sync.id)
        }
    }
    if (shell.syncsListed || syncs.syncs.isEmpty()) {
        item(key = "new-sync") {
            SidebarRow(
                stringResource(R.string.syncs_new),
                R.drawable.ic_add,
                { shell.task.navigate(NewSyncRoute()) },
                tint = MaterialTheme.colorScheme.primary,
                marked = null,
                indent = INDENT,
            )
        }
    }
}

private val INDENT = 12.dp

@Composable
private fun SyncItem(
    ferry: Ferry,
    places: PlacesState,
    syncs: SyncsState,
    sync: SyncOverview,
    marked: Boolean,
) {
    val shell = LocalShell.current
    val id = sync.sync.id
    val status = syncs.status(sync)
    val live = syncs.live[id]
    var menu by remember { mutableStateOf(false) }
    Box {
        SidebarRow(
            sync.sync.settings.name,
            status.icon(),
            { shell.show(Place.Sync(id)) },
            detail =
                if (live != null && live.total > 0u) {
                    stringResource(R.string.strip_progress, live.done.toLong(), live.total.toLong())
                } else {
                    stringResource(status.title())
                },
            tint = status.color(),
            marked = marked,
            indent = INDENT,
            onMenu = { menu = true },
            trailing = {
                SyncButton(
                    status,
                    sync.sync.settings.name,
                    live?.fraction,
                    locked = status is SyncStatus.Waiting && places.lockedVault(sync) != null,
                    onRun = { ferry.syncs.run(id) },
                    onStop = { ferry.syncs.stop(id) },
                    onReview = {
                        shell.show(Place.Sync(id))
                        shell.place.navigate(ReviewRoute(id))
                    },
                    onUnlock = {
                        places
                            .lockedVault(
                                sync,
                            )?.vault
                            ?.locationId
                            ?.let { shell.task.navigate(UnlockVaultRoute(it, "")) }
                    },
                )
            },
        )
        SyncMenu(ferry, id, sync.sync.settings.enabled, live != null, menu) { menu = false }
    }
}

/** The one button that fits how a sync is. It acts, and what is beside the sidebar stays. */
@Composable
private fun SyncButton(
    status: SyncStatus,
    name: String,
    fraction: Float?,
    locked: Boolean,
    onRun: () -> Unit,
    onStop: () -> Unit,
    onReview: () -> Unit,
    onUnlock: () -> Unit,
) {
    when {
        status == SyncStatus.Off -> {}

        status == SyncStatus.Syncing -> {
            val words = stringResource(R.string.sidebar_stop, name)
            val done =
                if (fraction == null) {
                    stringResource(R.string.sync_comparing)
                } else {
                    stringResource(R.string.percent, (fraction * PERCENT).toInt())
                }
            IconButton(
                onStop,
                Modifier.semantics {
                    contentDescription = words
                    stateDescription = done
                },
            ) {
                // How far it has got, round the square that stops it.
                Box(contentAlignment = Alignment.Center) {
                    val ring = Modifier.size(28.dp).clearAndSetSemantics {}
                    if (fraction == null) {
                        CircularProgressIndicator(ring, strokeWidth = 2.5.dp)
                    } else {
                        CircularProgressIndicator({ fraction }, ring, strokeWidth = 2.5.dp)
                    }
                    Symbol(R.drawable.ic_stop, Modifier.size(16.dp))
                }
            }
        }

        status == SyncStatus.NeedsApproval -> {
            IconButton(onReview) {
                Symbol(
                    R.drawable.ic_warning,
                    description = stringResource(R.string.sidebar_review, name),
                    tint = MaterialTheme.colorScheme.tertiary,
                )
            }
        }

        locked -> {
            IconButton(onUnlock) {
                Symbol(R.drawable.ic_lock_open, description = stringResource(R.string.sidebar_unlock, name))
            }
        }

        else -> {
            IconButton(onRun) {
                Symbol(
                    R.drawable.ic_play_circle,
                    description = stringResource(R.string.sidebar_run, name),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

private const val PERCENT = 100

@Composable
private fun SyncMenu(
    ferry: Ferry,
    id: Long,
    enabled: Boolean,
    running: Boolean,
    shown: Boolean,
    onDismiss: () -> Unit,
) {
    val shell = LocalShell.current

    @Composable
    fun Entry(
        words: Int,
        icon: Int,
        work: () -> Unit,
    ) = DropdownMenuItem(
        text = { Text(stringResource(words)) },
        leadingIcon = { Symbol(icon) },
        onClick = {
            onDismiss()
            work()
        },
    )

    fun list(list: SyncList) {
        shell.show(Place.Sync(id))
        shell.place.navigate(SyncListRoute(id, list))
    }
    DropdownMenu(shown, onDismiss) {
        when {
            running -> Entry(R.string.stop, R.drawable.ic_stop) { ferry.syncs.stop(id) }
            enabled -> Entry(R.string.sync_now, R.drawable.ic_sync) { ferry.syncs.run(id) }
        }
        Entry(R.string.trash_title, R.drawable.ic_delete) { list(SyncList.TRASH) }
        Entry(R.string.options, R.drawable.ic_settings) { list(SyncList.OPTIONS) }
        Entry(
            if (enabled) R.string.sidebar_turn_off else R.string.sidebar_turn_on,
            if (enabled) R.drawable.ic_pause else R.drawable.ic_play_circle,
        ) {
            ferry.launch {
                ferry.core.setSyncEnabled(id, !enabled)
                ferry.syncs.reload()
            }
        }
    }
}

private fun LazyListScope.recentRows(
    places: PlacesState,
    recent: List<RecentPlace>,
    shell: Shell,
) {
    if (recent.isEmpty()) return
    item(key = "recent-folders") { Heading(stringResource(R.string.sidebar_recent_folders)) }
    items(recent, key = { "recent-${it.locationId}/${it.path}" }) { place ->
        val location = places.name(place.locationId)
        val above = parentPath(place.path)
        SidebarRow(
            lastName(place.path).ifEmpty { location },
            R.drawable.ic_folder,
            { shell.show(Place.Folder(place.locationId, place.path)) },
            detail =
                when {
                    place.path.isEmpty() -> null
                    above.isEmpty() -> location
                    else -> "$location › $above"
                },
        )
    }
}
