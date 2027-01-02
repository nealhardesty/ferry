package com.roadwaffle.ferry.ui.browse

import android.widget.Toast
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.ItemPlace

// A file that is a row of its own somewhere else than in its folder: in Recents, Favorites, Continue Reading or among
// what was found. It opens from there, and it leads to its folder (SPEC §16.2).

/** Opens the folder a file is in, in the same pane, with the file in sight and marked. */
@Composable
internal fun rememberShowInFolder(onOpen: (Long, String) -> Unit): (ItemPlace) -> Unit {
    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    return { place ->
        shell.sought = area to place
        onOpen(place.locationId, parentPath(place.path))
    }
}

/** Opens a file by its row. One that is gone is not opened: [GoneRow] says so. */
@Composable
internal fun rememberRowOpener(
    ferry: Ferry,
    onView: (Long, String) -> Unit,
    onFolder: (Long, String) -> Unit,
): (ItemPlace) -> Unit {
    val open = rememberPathOpener(ferry, onView, onFolder)
    val scope = rememberCoroutineScope()
    var opening by remember { mutableStateOf<Job?>(null) }
    return { place ->
        val places = ferry.places.state.value
        if (!places.canOpen(place.locationId)) {
            // The folder says that its card is out or its vault locked, and has the button that helps.
            onFolder(place.locationId, parentPath(place.path))
        } else if (opening?.isActive != true) {
            ferry.gone.value = null
            opening =
                scope.launch {
                    val answer = CompletableDeferred<Boolean>()
                    // A server may answer after the file was opened. The list then offers it when somebody is back.
                    ferry.launch {
                        val isGone = ferry.isGone(place)
                        if (isGone) ferry.gone.value = place
                        answer.complete(isGone)
                    }
                    if (withTimeoutOrNull(PATIENCE_MS) { answer.await() } != true) open(place.locationId, place.path)
                }
        }
    }
}

/** Only a place that has answered knows it. What else is wrong the viewer says, and what to do. */
private suspend fun Ferry.isGone(place: ItemPlace): Boolean {
    try {
        core.stat(place.locationId, place.path)
    } catch (_: FerryException.NotFound) {
        return true
    } catch (_: FerryException) {
        return false
    }
    return false
}

/** Says that a file of this list is gone, and offers to take out its row. */
@Composable
internal fun GoneRow(
    ferry: Ferry,
    places: PlacesState,
    @StringRes remove: Int,
    isListed: (ItemPlace) -> Boolean,
    onRemove: suspend (ItemPlace) -> Unit,
) {
    val gone by ferry.gone.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val place = gone?.takeIf(isListed) ?: return
    ConfirmDialog(
        title = stringResource(R.string.recents_gone),
        body = places.describe(place.locationId, place.path),
        confirm = stringResource(remove),
        onDismiss = { ferry.gone.value = null },
    ) { scope.launch { quietly { onRemove(place) } } }
}

/** Takes the file this folder was opened for, and says it when that one is not here any more. */
@Composable
internal fun Seeks(
    model: FolderModel,
    notThere: String?,
) {
    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    val sought = shell.sought
    LaunchedEffect(sought) {
        val (pane, place) = sought ?: return@LaunchedEffect
        if (pane != area || place.locationId != model.locationId || parentPath(place.path) != model.path) {
            return@LaunchedEffect
        }
        shell.sought = null
        model.bring(place.path)
    }
    val context = LocalContext.current
    val resources = LocalResources.current
    LaunchedEffect(notThere) {
        notThere ?: return@LaunchedEffect
        Toast
            .makeText(
                context,
                resources.getString(R.string.folder_not_there, lastName(notThere)),
                Toast.LENGTH_LONG,
            ).show()
        model.notThereSaid()
    }
}

/**
 * Scrolls a folder's list to a file, into the middle. [rows] are the files and what stands between them, which end the
 * list but for the line at its foot: what stands above them comes and goes.
 */
@Composable
internal fun BringsIntoSight(
    list: LazyGridState,
    sight: Sight?,
    rows: List<String>,
    onSeen: () -> Unit,
) {
    val now by rememberUpdatedState(rows)
    // A folder that somebody comes back to stays where it was.
    var seen by rememberSaveable { mutableIntStateOf(0) }
    LaunchedEffect(sight) {
        if (sight == null || sight.count == seen) return@LaunchedEffect
        // Again when a line above came in meanwhile, or when the rows had yet to be laid out.
        repeat(TRIES) {
            val row = now.indexOf(sight.path)
            val count = snapshotFlow { list.layoutInfo.totalItemsCount }.first { it > now.size }
            if (row >= 0) {
                val room = list.layoutInfo.viewportSize.height
                list.scrollToItem(indexOfRow(row, now.size, count), -room * 2 / 5)
            }
            delay(SETTLE_MS)
            if (list.layoutInfo.visibleItemsInfo.any { it.key == sight.path }) {
                seen = sight.count
                return@LaunchedEffect onSeen()
            }
        }
    }
}

/** Where a row is in a list of [count], of which the last is the line at its foot. */
internal fun indexOfRow(
    row: Int,
    rows: Int,
    count: Int,
): Int = (count - 1 - rows + row).coerceAtLeast(0)

/** The ground of the file that was looked for. The keyboard and a screen reader go on from it. */
@Composable
internal fun Modifier.marked(from: FocusRequester): Modifier =
    background(MaterialTheme.colorScheme.secondaryContainer).focusRequester(from).focusable()

/** How long a row waits to know whether its file is there. */
private const val PATIENCE_MS = 1000L
private const val TRIES = 12
private const val SETTLE_MS = 60L
