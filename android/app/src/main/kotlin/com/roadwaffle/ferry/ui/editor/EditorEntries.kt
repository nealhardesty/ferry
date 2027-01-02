package com.roadwaffle.ferry.ui.editor

import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.browse.isReadable
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.wide.Area
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.Shell
import com.roadwaffle.ferry.ui.wide.on
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.childPath
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.ItemKind

/** Edit in a text's menu. Where it cannot be, it is off and says why, so that nobody looks for it elsewhere. */
@Composable
internal fun EditItem(
    item: BrowseItem,
    onDismiss: () -> Unit,
) {
    val isText = item.kind == ItemKind.FILE && Viewer.of(item.path)?.isText == true
    if (!isText || item.isFerryInternal || !item.isReadable) return
    val navigator = LocalNavigator.current
    val why =
        when {
            item.readOnly -> R.string.folder_read_only
            (item.size ?: 0uL) > TextFiles.EDIT_LIMIT.toULong() -> R.string.editor_too_large
            else -> null
        }
    DropdownMenuItem(
        text = { Text(stringResource(R.string.editor_edit)) },
        onClick = {
            onDismiss()
            navigator.navigate(ViewerRoute(item.locationId, item.path, editing = true))
        },
        enabled = why == null,
        leadingIcon = { Symbol(R.drawable.ic_edit) },
        trailingIcon = why?.let { { Text(stringResource(it)) } },
    )
}

/** In a vault that locked: what was typed there is not lost. */
@Composable
internal fun KeptInVault(
    ferry: Ferry,
    locationId: Long,
) {
    val kept by ferry.texts.drafts.secret
        .collectAsStateWithLifecycle()
    if (locationId in kept) Note(stringResource(R.string.editor_vault_kept))
}

/** "NAS › Documents › Lease.txt". */
internal fun PlacesState.wayTo(
    locationId: Long,
    path: String,
): String = (listOf(name(locationId)) + path.split('/')).joinToString(" › ")

/** Once after Ferry was ended with something unsaved in it: the way back to it. */
@Composable
internal fun KeptText(
    ferry: Ferry,
    shell: Shell,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var draft by remember { mutableStateOf<Draft?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(places.loaded) {
        // A text that is on the screen again says it itself.
        val isShown =
            shell.panes.any {
                shell
                    .pane(it)
                    .controller.currentBackStackEntry
                    ?.on<ViewerRoute>() == true
            }
        if (places.loaded) draft = ferry.texts.leftBehind().takeIf { !isShown }
    }
    val left = draft ?: return
    val later = { draft = null }
    Question(
        stringResource(R.string.editor_launch, lastName(left.path)),
        stringResource(R.string.editor_launch_advice, places.wayTo(left.locationId, left.path)),
        listOf(
            Answer(R.string.open) {
                draft = null
                scope.launch {
                    // Whoever opens it for its changes is not asked again whether they want them.
                    quietly { ferry.texts.drafts.keep(left.copy(returns = true)) }
                    shell.place.navigate(ViewerRoute(left.locationId, left.path, editing = true))
                }
            },
            Answer(R.string.editor_discard, isFinal = true) {
                draft = null
                scope.launch { quietly { ferry.texts.drafts.forget(left.locationId, left.path) } }
            },
            Answer(R.string.editor_later, onClick = later),
        ),
        later,
    )
}

/** What the notes on a document are called: beside it, and readable anywhere. */
internal fun notesPath(document: String): String =
    childPath(parentPath(document), lastName(document).substringBeforeLast('.') + " notes.md")

/** The notes on a document: those that are there, or new ones that begin with its name. */
internal suspend fun CoreInterface.notesOn(
    locationId: Long,
    document: String,
): String {
    val path = notesPath(document)
    try {
        stat(locationId, path)
    } catch (_: FerryException.NotFound) {
        val title = lastName(document).substringBeforeLast('.')
        newFile(locationId, parentPath(document), lastName(path), "# $title\n\n".toByteArray())
    }
    return path
}

/** Opens the notes on a document beside it (SPEC §22.10); `null` where there can be none. */
@Composable
internal fun rememberNotes(
    ferry: Ferry,
    shell: Shell,
    area: Area,
    locationId: Long,
    document: String,
): (() -> Unit)? {
    val mayWrite by produceState(false, locationId) { quietly { value = ferry.core.isWritable(locationId) } }
    var problem by remember { mutableStateOf<Problem?>(null) }
    val scope = rememberCoroutineScope()
    ProblemDialog(problem, { problem = null })
    if (!mayWrite) return null
    return {
        scope.launch {
            try {
                val path = ferry.core.notesOn(locationId, document)
                val there = shell.other(area)?.let { shell.pane(it).controller.currentBackStackEntry }
                val isOpen =
                    there?.on<ViewerRoute>() == true &&
                        there.toRoute<ViewerRoute>().let { it.locationId == locationId && it.path == path }
                if (isOpen) {
                    shell.useOther()
                } else {
                    shell.openOther(
                        area,
                        then = ViewerRoute(locationId, path, editing = true),
                    )
                }
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.problem()
            }
        }
    }
}
