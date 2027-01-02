package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.DropSpot
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalDrops
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.folderOfRow
import com.roadwaffle.ferry.ui.wide.recentFolders
import com.roadwaffle.ferry.ui.wide.takesDrops
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.FavouritePlace
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.RecentPlace

/** The folders somebody was in last, read again whenever this list comes back to the screen. */
@Composable
internal fun rememberRecentFolders(
    ferry: Ferry,
    places: PlacesState,
): State<List<RecentPlace>> {
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    val kept = settings.values.filterKeys { it.startsWith("recents.") }
    return produceState(emptyList(), places, kept) { value = recentFolders(ferry) ?: value }
}

/** Below the locations, as on an iPhone. Nothing at all while there are none. */
internal fun LazyListScope.recentFolders(
    places: PlacesState,
    recent: List<RecentPlace>,
    onOpen: (Long, String) -> Unit,
) {
    // The top of a place is in the list above.
    val shown = recent.filter { it.path.isNotEmpty() && places.location(it.locationId) != null }
    if (shown.isEmpty()) return
    item(key = "recents") { SectionTitle(R.string.home_recent_folders) }
    items(shown, key = { "recent-${it.locationId}/${it.path}" }) { place ->
        Row(
            title = lastName(place.path),
            icon = R.drawable.ic_folder,
            detail = places.above(place.locationId, place.path),
            modifier = Modifier.litBy(Place.Folder(place.locationId, place.path)),
            onClick = { onOpen(place.locationId, place.path) },
        )
    }
}

/** Files that are dropped on a row go into the folder it stands for. */
@Composable
internal fun Modifier.takesPlaceDrops(
    list: LazyListState,
    places: PlacesState,
    recent: List<RecentPlace>,
    onOpen: (Long, String) -> Unit,
): Modifier {
    val area = LocalArea.current ?: LocalShell.current.active
    val now by rememberUpdatedState(places)
    val last by rememberUpdatedState(recent)
    val open by rememberUpdatedState(onOpen)
    val spot =
        remember(list, area) {
            DropSpot(
                area,
                list,
                base = { null },
                row = { folderOfRow(it.toString(), now, last) },
                open = { open(it.locationId, it.path) },
            )
        }
    return takesDrops(spot)
}

/** While something is held over the row that stands for [folder]. */
@Composable
internal fun Modifier.litBy(folder: Place.Folder): Modifier {
    val drops = LocalDrops.current
    val area = LocalArea.current ?: LocalShell.current.active
    val held = drops.overRow && drops.over == area to folder
    return if (held) background(MaterialTheme.colorScheme.primaryContainer) else this
}

@Composable
internal fun FavoriteRow(
    ferry: Ferry,
    places: PlacesState,
    favorite: FavouritePlace,
    modifier: Modifier,
    onOpen: (Long, String) -> Unit,
    onClick: () -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    val lit = if (favorite.isFolder) Modifier.litBy(Place.Folder(favorite.locationId, favorite.path)) else Modifier
    Row(
        title = favorite.name,
        icon = if (favorite.isFolder) R.drawable.ic_folder else symbolOf(favorite.path),
        detail = places.name(favorite.locationId),
        modifier = modifier.then(lit),
        onLongClick = { menu = true },
        onClick = onClick,
        trailing = {
            // The menu hangs from its button, not from the row.
            Box {
                SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                FavoriteMenu(ferry, places, favorite, menu, { menu = false }, onOpen)
            }
        },
    )
}

/** Takes a favorite out of the list or moves it in it. Nothing happens to the file or the folder. */
@Composable
internal fun FavoriteMenu(
    ferry: Ferry,
    places: PlacesState,
    favorite: FavouritePlace,
    shown: Boolean,
    onDismiss: () -> Unit,
    onOpen: (Long, String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }

    fun attempt(work: suspend () -> Unit) {
        onDismiss()
        scope.launch {
            try {
                work()
                ferry.places.reload()
            } catch (error: Exception) {
                if (!error.isCancelled()) problem = error.problem()
            }
        }
    }
    val showInFolder = rememberShowInFolder(onOpen)
    val ids = places.favourites.map { it.id }
    DropdownMenu(shown, onDismiss) {
        if (!favorite.isFolder && places.canOpen(favorite.locationId)) {
            MenuItem(R.string.show_in_folder, R.drawable.ic_folder_open) {
                onDismiss()
                showInFolder(ItemPlace(favorite.locationId, favorite.path))
            }
        }
        for ((words, icon, by) in MOVES) {
            val order = moved(ids, favorite.id, by) ?: continue
            MenuItem(words, icon) { attempt { ferry.core.reorderFavourites(order) } }
        }
        MenuItem(R.string.folder_unfavorite, R.drawable.ic_star_filled) {
            attempt { ferry.core.removeFavourite(favorite.locationId, favorite.path) }
        }
    }
    ProblemDialog(problem, { problem = null })
}

private val MOVES =
    listOf(
        Triple(R.string.favorite_up, R.drawable.ic_arrow_circle_up, -1),
        Triple(R.string.favorite_down, R.drawable.ic_arrow_circle_down, 1),
    )

/** The list with [id] one place further up or down; `null` where it cannot go any further. */
internal fun moved(
    ids: List<Long>,
    id: Long,
    by: Int,
): List<Long>? {
    val from = ids.indexOf(id)
    val to = from + by
    if (from < 0 || to !in ids.indices) return null
    return ids.toMutableList().apply { add(to, removeAt(from)) }
}
