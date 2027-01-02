package com.roadwaffle.ferry.ui.automation

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.isZip
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.viewing
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.Shell
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.EntryKind

/**
 * Opens what a `ferry://open` link names, in the pane in use: a folder, or a file over the folder it is in.
 * Whether there was such a location.
 */
internal suspend fun Shell.openLinked(
    ferry: Ferry,
    to: Destination.Folder,
): Boolean {
    val places = ferry.places.state.first { it.loaded }
    if (places.location(to.locationId) == null) return false
    val isFile = to.path.isNotEmpty() && isFile(ferry.core, to)
    show(Place.Folder(to.locationId, if (isFile) parentPath(to.path) else to.path))
    // What Ferry cannot show itself is found in its folder, and not handed to another app because a link said so.
    // Out of a vault that is locked it can open nothing yet: the folder says so, and how to unlock it.
    val locked = places.vaults.any { it.vault.locationId == to.locationId && !it.unlocked }
    if (isFile && !locked && (isZip(to.path) || Viewer.of(to.path) != null)) {
        place.controller.navigate(viewing(to.locationId, to.path))
    }
    return true
}

/** A store that does not answer soon is not waited for: the name then has to do. */
private suspend fun isFile(
    core: CoreInterface,
    to: Destination.Folder,
): Boolean {
    var kind: EntryKind? = null
    withTimeoutOrNull(PATIENCE_MS) { quietly { kind = core.stat(to.locationId, to.path).kind } }
    return kind?.let { it != EntryKind.FOLDER } ?: (isZip(to.path) || Viewer.of(to.path) != null)
}

private const val PATIENCE_MS = 2500L

@Composable
internal fun LinkGone(
    /** Otherwise another app asked for a vault or a favorite. */
    byLink: Boolean,
    onDismiss: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    confirmButton = { TextButton(onDismiss) { Text(stringResource(R.string.ok)) } },
    title = {
        AwayFromFold()
        Text(stringResource(if (byLink) R.string.link_gone_title else R.string.asked_gone_title))
    },
    text = { Text(stringResource(if (byLink) R.string.link_gone_body else R.string.asked_gone_body)) },
)
