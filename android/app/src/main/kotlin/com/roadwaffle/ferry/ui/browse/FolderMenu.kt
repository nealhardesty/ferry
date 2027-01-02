package com.roadwaffle.ferry.ui.browse

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.runtime.carrying
import com.roadwaffle.ferry.runtime.folder
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.wide.LocalShell
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind

/** What brings something into this folder. Paste is there only while there is something to paste. */
@Composable
internal fun AddingItems(
    adding: Adding,
    onDismiss: () -> Unit,
) {
    if (adding.canPaste()) {
        MenuItem(R.string.paste, R.drawable.ic_content_paste) {
            onDismiss()
            adding.paste()
        }
    }
    MenuItem(R.string.add_from_files, R.drawable.ic_add) {
        onDismiss()
        adding.files()
    }
    MenuItem(R.string.add_from_photos, R.drawable.ic_image) {
        onDismiss()
        adding.photos()
    }
}

/** What is about the folder on the screen as a place, and the way to everything that is copied. */
@Composable
internal fun PlaceItems(
    ferry: Ferry,
    places: PlacesState,
    locationId: Long,
    path: String,
    model: FolderModel,
    onDismiss: () -> Unit,
    onRemove: (Removing) -> Unit,
) {
    val shell = LocalShell.current
    val isFavorite = places.favourites.any { it.locationId == locationId && it.path == path }
    if (places.mayFavor(locationId, path)) {
        MenuItem(
            if (isFavorite) R.string.folder_unfavorite else R.string.folder_favorite,
            if (isFavorite) R.drawable.ic_star_filled else R.drawable.ic_star,
        ) {
            onDismiss()
            model.setFavoriteHere(!isFavorite)
        }
    }
    MenuItem(R.string.transfers_title, R.drawable.ic_swap_vert) {
        onDismiss()
        shell.task.navigate(TransfersRoute)
    }
    // A repository is removed in its own settings, which say what stays.
    if (path.isEmpty() && locationId !in places.repositories && places.listed.any { it.id == locationId }) {
        val vault = places.vaults.firstOrNull { it.vault.locationId == locationId }
        MenuItem(
            if (vault == null) R.string.location_remove else R.string.removal_vault_ask,
            R.drawable.ic_delete,
            destructive = true,
        ) {
            onDismiss()
            onRemove(vault?.let { Removing.Vault(it.vault.id) } ?: Removing.Location(locationId))
        }
    }
}

/** What the menu of the selection has for one thing alone. */
@Composable
internal fun OneItems(
    shown: Shown,
    onDismiss: () -> Unit,
    onDone: () -> Unit,
) {
    val item = shown.item
    if (shown.isChangeable) {
        MenuItem(R.string.rename, R.drawable.ic_edit) {
            onDismiss()
            shown.onRename()
        }
        if (item.isCarried && shown.onPage == null) {
            MenuItem(R.string.duplicate, R.drawable.ic_content_copy) {
                onDismiss()
                shown.onDuplicate()
                onDone()
            }
        }
    }
    MenuItem(R.string.info, R.drawable.ic_info) {
        onDismiss()
        shown.onInfo()
    }
    if (item.kind == ItemKind.FOLDER && !item.isShare) shown.syncItems(onDismiss)
}

/** Under the bar of a selection: why Copy, Move or Share is not there. */
@Composable
internal fun WhyNot(picked: List<BrowseItem>) {
    val damaged = picked.count { it.isDamaged }
    val words =
        when {
            damaged > 0 -> pluralStringResource(R.plurals.select_damaged, damaged, damaged)
            picked.any { it.isShare } -> stringResource(R.string.select_shares)
            picked.any { it.source != null } -> stringResource(R.string.select_not_here)
            else -> return
        }
    Note(words, Modifier.testTag("why-not"))
}

@Composable
internal fun renameSwipe(shown: Shown): List<SwipeAct> =
    if (!shown.canSwipe) {
        emptyList()
    } else {
        listOf(
            SwipeAct(
                R.string.rename,
                R.drawable.ic_edit,
                MaterialTheme.colorScheme.secondaryContainer,
                MaterialTheme.colorScheme.onSecondaryContainer,
                shown.onRename,
            ),
        )
    }

/** Move and Delete, Delete outermost as on an iPhone. It still asks. */
@Composable
internal fun awaySwipe(shown: Shown): List<SwipeAct> {
    if (!shown.canSwipe) return emptyList()
    val delete =
        SwipeAct(
            R.string.delete,
            R.drawable.ic_delete,
            MaterialTheme.colorScheme.error,
            MaterialTheme.colorScheme.onError,
        ) { shown.onAct(ActKind.DELETE) }
    if (!shown.item.isReadable || shown.onPage != null) return listOf(delete)
    val move =
        SwipeAct(
            R.string.swipe_move,
            R.drawable.ic_drive_file_move,
            MaterialTheme.colorScheme.tertiaryContainer,
            MaterialTheme.colorScheme.onTertiaryContainer,
        ) { shown.onAct(ActKind.MOVE) }
    return listOf(move, delete)
}

private val Shown.canSwipe: Boolean
    get() = ticked == null && isChangeable && !item.isFerryInternal && model.state.value.writable

/** Names in a vault are kept nowhere else, so of a vault only the whole can be a favorite (SPEC §10.5). */
internal fun PlacesState.mayFavor(
    locationId: Long,
    path: String,
): Boolean = path.isEmpty() || mayRemember(locationId)

/** The folders of a location that are known to hold a vault Ferry has. */
internal fun PlacesState.vaultFolders(locationId: Long): Set<String> =
    vaults
        .mapNotNull { location(it.vault.storageLocationId) }
        .filter { it.hidden && it.parentLocationId == locationId }
        .map { it.folder }
        .toSet()

/** Whether a sync runs now on this very folder, and not only on one it is in. */
internal fun SyncsState.isRunningOn(
    places: PlacesState,
    locationId: Long,
    path: String,
): Boolean =
    live.isNotEmpty() &&
        carrying(places, locationId, path).any { it.path.isEmpty() && it.sync.sync.id in live }
