package com.roadwaffle.ferry.ui.wide

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.navigation.compose.currentBackStackEntryAsState
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Transfers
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

/** Copies or moves what was dropped. A name that is taken is asked about, as from the menus. */
fun Transfers.carry(
    plan: DropPlan,
    onto: Place.Folder,
) = if (plan.moves) move(plan.what, onto.locationId, onto.path) else copy(plan.what, onto.locationId, onto.path)
