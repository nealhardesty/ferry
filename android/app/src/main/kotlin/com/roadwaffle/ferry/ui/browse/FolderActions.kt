package com.roadwaffle.ferry.ui.browse

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.drive.deleteWords
import com.roadwaffle.ferry.ui.drive.driveOf
import com.roadwaffle.ferry.ui.drive.openedInDrive
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.wide.Card
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.problemFor
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.SelectionSize
import java.io.File

/**
 * Fetches files if they have to be, with a dialog that can stop it, and hands them to [use]. The
 * returned function begins it. What [use] cannot do it says by returning `false`.
 */
@Composable
fun rememberFetch(
    ferry: Ferry,
    /** The zip the files are in, when they are in one. */
    archive: ItemPlace? = null,
    use: suspend (List<File>, List<String>) -> Boolean,
): (List<ItemPlace>) -> Unit {
    val scope = rememberCoroutineScope()
    var work by remember { mutableStateOf<Job?>(null) }
    var name by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<Problem?>(null) }
    if (work != null) {
        AlertDialog(
            onDismissRequest = {},
            confirmButton = { TextButton({ work?.cancel() }) { Text(stringResource(R.string.stop)) } },
            title = { Text(stringResource(R.string.folder_opening, name)) },
            text = { LinearProgressIndicator() },
        )
    }
    ProblemDialog(problem, { problem = null })
    return { places ->
        if (work == null) {
            work =
                scope.launch {
                    try {
                        val files =
                            places.map { (locationId, path) ->
                                name = lastName(path)
                                if (archive != null) return@map File(ferry.core.openArchiveEntry(archive, path))
                                val job = ferry.core.openFile(locationId, path)
                                try {
                                    File(job.wait().localPath)
                                } catch (stopped: CancellationException) {
                                    job.cancel()
                                    throw stopped
                                }
                            }
                        if (archive ==
                            null
                        ) {
                            places.forEach {
                                quietly {
                                    ferry.core.noteRecent(
                                        it.locationId,
                                        it.path,
                                        isFolder = false,
                                    )
                                }
                            }
                        }
                        if (!use(files, places.map { it.path })) problem = noApp
                    } catch (error: Exception) {
                        if (!error.isCancelled()) problem = error.problem()
                    } finally {
                        work = null
                    }
                }
        }
    }
}

internal val noApp =
    problemFor(ErrorDetail("app.no-app", false, null, null), ErrorKind.UNSUPPORTED)

/**
 * Opens a file: in Ferry when it can show it, or else in the app the person has for it. One that a sync keeps
 * off this device opens from its source, and nobody is told to go and find it there (SPEC §17.3).
 */
@Composable
fun rememberFileOpener(
    ferry: Ferry,
    onView: (Long, String) -> Unit,
): (BrowseItem) -> Unit {
    val context = LocalContext.current
    val fetch = rememberFetch(ferry) { files, paths -> context.show(files.single(), paths.single()) }
    return { item ->
        val place = item.opensFrom
        when {
            context.openedInDrive(ferry, item) -> Unit
            Viewer.of(place.path) != null || isZip(place.path) -> onView(place.locationId, place.path)
            else -> fetch(listOf(place))
        }
    }
}

/**
 * Opens a favorite or a recent file by where it is. What has no content on a Drive is not known from its name, so
 * there a file Ferry cannot show itself is shown in its folder.
 */
@Composable
fun rememberPathOpener(
    ferry: Ferry,
    onView: (Long, String) -> Unit,
    onFolder: (Long, String) -> Unit,
): (Long, String) -> Unit {
    val context = LocalContext.current
    val fetch = rememberFetch(ferry) { files, paths -> context.show(files.single(), paths.single()) }
    return { location, path ->
        when {
            Viewer.of(path) != null || isZip(path) -> onView(location, path)

            ferry.places.state.value
                .driveOf(location) != null -> onFolder(location, parentPath(path))

            else -> fetch(listOf(ItemPlace(location, path)))
        }
    }
}

/** What a long press on a file in Favorites or Recents offers: the folder it is in, with all that can be done to it. */
@Composable
fun ShowInFolder(
    shown: Boolean,
    onDismiss: () -> Unit,
    onFolder: () -> Unit,
) = DropdownMenu(shown, onDismiss) {
    MenuItem(R.string.show_in_folder, R.drawable.ic_folder_open) {
        onDismiss()
        onFolder()
    }
}

/** Where an item is opened from: itself, or for one "Not on this device" the folder it is synced from. */
val BrowseItem.opensFrom: ItemPlace get() = source ?: ItemPlace(locationId, path)

/** Sends files to another app, through the system's own sheet. */
@Composable
fun rememberSharer(ferry: Ferry): (List<BrowseItem>) -> Unit {
    val context = LocalContext.current
    val fetch = rememberFetch(ferry) { files, paths -> context.share(files, paths) }
    return { items -> fetch(items.map { it.opensFrom }) }
}

/** One question with the count before anything is deleted: there is no trash here (SPEC §17.1). */
@Composable
fun DeleteDialog(
    ferry: Ferry,
    what: Selection,
    onDismiss: () -> Unit,
    onDone: () -> Unit = {},
) {
    val context = LocalContext.current
    var size by remember { mutableStateOf<SelectionSize?>(null) }
    LaunchedEffect(what) { quietly { size = ferry.core.measure(what.locationId, what.paths) } }
    val one = what.paths.singleOrNull()?.let(::lastName)
    val count = what.paths.size
    val measured =
        size?.takeIf { it.files + it.folders > 1uL }?.let {
            val files = it.files.toInt()
            pluralStringResource(R.plurals.delete_holds, files, files, bytes(context, it.bytes)) + " "
        }
    ConfirmDialog(
        title =
            if (one != null) {
                stringResource(R.string.folder_delete_title, one)
            } else {
                pluralStringResource(R.plurals.delete_title, count, count)
            },
        body = measured.orEmpty() + stringResource(ferry.deleteWords(what)),
        confirm = stringResource(R.string.delete),
        destructive = true,
        onDismiss = onDismiss,
    ) {
        quietly { ferry.transfers.delete(what) }
        onDone()
    }
}

/** Asks where files go when another app shared them, then brings them in. */
@Composable
fun SharedToFerry(ferry: Ferry) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val given by Inbox.pending.collectAsStateWithLifecycle()
    var problem by remember { mutableStateOf<Problem?>(null) }
    if (given.isNotEmpty()) {
        val count = given.size
        Card(shown = true, onDismiss = { Inbox.pending.value = emptyList() }) {
            ChooseDestination(
                ferry,
                title = pluralStringResource(R.plurals.share_in_title, count, count),
                confirm = stringResource(R.string.share_in_here),
                onCancel = { Inbox.pending.value = emptyList() },
            ) { location, folder ->
                // Kept here: [given] is empty as soon as the inbox is.
                val shared = given
                Inbox.pending.value = emptyList()
                scope.launch {
                    try {
                        val files = Inbox.take(context, shared)
                        ferry.transfers.bringIn(files, location, folder)
                    } catch (error: Exception) {
                        if (!error.isCancelled()) problem = error.problem()
                    }
                }
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}

private fun type(path: String) =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(
        path.substringAfterLast('/').substringAfterLast('.', "").lowercase(),
    ) ?: "application/octet-stream"

private fun Context.address(file: File): Uri = FileProvider.getUriForFile(this, "$packageName.files", file)

/** Opens a file in the app the person has for it. Whether there was one. */
fun Context.show(
    file: File,
    path: String,
): Boolean =
    try {
        startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(address(file), type(path))
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
        )
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

fun Context.share(
    files: List<File>,
    paths: List<String>,
): Boolean {
    val uris = ArrayList(files.map(::address))
    val types = paths.map(::type).toSet()
    val send =
        if (uris.size == 1) {
            Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris.single())
        } else {
            Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
    send.type = types.singleOrNull() ?: "*/*"
    // The leave to read goes with the clip, so that the system's sheet can show the files too.
    send.clipData =
        ClipData.newUri(contentResolver, null, uris.first()).apply {
            uris.drop(1).forEach { addItem(ClipData.Item(it)) }
        }
    send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    startActivity(Intent.createChooser(send, null))
    return true
}
