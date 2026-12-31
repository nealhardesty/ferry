package com.roadwaffle.ferry.ui.wide

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Transfers
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.words.lastName

/** The folder the other pane is in, for what can be copied or moved there; `null` with one pane. */
@Composable
fun otherFolder(): Place.Folder? {
    val shell = LocalShell.current
    val other = shell.other(LocalArea.current ?: shell.active) ?: return null
    // Read so that this is looked at again when that pane goes somewhere else.
    val entry by shell.pane(other).controller.currentBackStackEntryAsState()
    return entry?.let { shell.folderOf(other) }
}

/** Whether files can be put there: the list of a server's shares takes none. */
fun PlacesState.takesFiles(folder: Place.Folder): Boolean {
    val location = location(folder.locationId) ?: return false
    return folder.path.isNotEmpty() || !isShareTop(location)
}

fun PlacesState.nameOf(folder: Place.Folder): String =
    if (folder.path.isEmpty()) name(folder.locationId) else lastName(folder.path)

/** What a pane shows, in a few words: a file, a folder, a sync, or the place it is in. */
@Composable
fun Shell.nameOf(
    ferry: Ferry,
    area: Area,
): String {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val entry by pane(area).controller.currentBackStackEntryAsState()
    val now = entry
    if (now?.on<ViewerRoute>() == true) return lastName(now.toRoute<ViewerRoute>().path)
    return when (val place = folderOf(area) ?: fact(now)?.place) {
        is Place.Folder -> {
            places.nameOf(place)
        }

        is Place.Sync -> {
            syncs
                .sync(place.id)
                ?.sync
                ?.settings
                ?.name
                .orEmpty()
        }

        Place.Syncs -> {
            stringResource(R.string.nav_syncs)
        }

        Place.Recents -> {
            stringResource(R.string.nav_recents)
        }

        Place.Elsewhere, null -> {
            stringResource(R.string.nav_browse)
        }
    }
}

/** Copies or moves what was dropped. A name that is taken is asked about, as from the menus. */
fun Transfers.carry(
    plan: DropPlan,
    onto: Place.Folder,
) = if (plan.moves) move(plan.what, onto.locationId, onto.path) else copy(plan.what, onto.locationId, onto.path)
