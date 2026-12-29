package com.roadwaffle.ferry.ui.browse

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Carried
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.carrying
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemMark
import java.io.File

/** One folder and what can be done in it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onBack: () -> Unit,
    onOpen: (String) -> Unit,
    onSync: (String) -> Unit,
) {
    val model = viewModel { FolderModel(ferry.core, ferry.events, locationId, path) }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val location = places.location(locationId)
    val onlyShares = path.isEmpty() && location != null && places.isShareTop(location)
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    val noApp = stringResource(R.string.folder_no_app)
    var menu by remember { mutableStateOf(false) }
    var makes by remember { mutableStateOf(false) }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        if (path.isEmpty()) places.name(locationId) else lastName(path),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    if (!onlyShares) {
                        SymbolButton(R.drawable.ic_create_new_folder, R.string.folder_new) { makes = true }
                    }
                    SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                    DropdownMenu(menu, { menu = false }) {
                        if (!onlyShares) {
                            MenuItem(R.string.folder_sync, R.drawable.ic_sync) {
                                menu = false
                                onSync(path)
                            }
                        }
                        MenuItem(
                            if (state.showHidden) R.string.folder_hide_hidden else R.string.folder_show_hidden,
                            if (state.showHidden) R.drawable.ic_visibility_off else R.drawable.ic_visibility,
                        ) {
                            menu = false
                            model.setShowHidden(!state.showHidden)
                        }
                        MenuItem(R.string.refresh, R.drawable.ic_refresh) {
                            menu = false
                            model.refresh()
                        }
                    }
                },
            )
        },
    ) { padding ->
        PullToRefreshBox(state.refreshing && state.loaded, model::refresh, Modifier.padding(padding).fillMaxSize()) {
            LazyColumn(Modifier.fillMaxSize().testTag("folder")) {
                state.problem?.let { problem -> item { ProblemRow(problem) } }
                if (onlyShares && state.items.isNotEmpty()) item { Note(stringResource(R.string.folder_shares_only)) }
                items(state.items, key = { it.path }) { item ->
                    ItemRow(
                        item,
                        model,
                        onClick = {
                            if (item.kind == ItemKind.FOLDER) {
                                onOpen(item.path)
                            } else {
                                model.open(item) { copy ->
                                    if (!context.show(File(copy.localPath), item.extension)) {
                                        scope.launch { snackbar.showSnackbar(noApp) }
                                    }
                                }
                            }
                        },
                        onSync = { onSync(item.path) },
                        carried = syncs.carrying(places, locationId, item.path),
                        onRun = { ferry.syncs.run(it) },
                    )
                }
            }
            if (!state.loaded) {
                Waiting()
            } else if (state.items.isEmpty() && state.problem == null && !state.refreshing) {
                EmptyState(R.drawable.ic_folder_open, stringResource(R.string.folder_empty), null)
            }
        }
    }
    if (makes) {
        NameDialog(
            stringResource(R.string.folder_new_title),
            stringResource(R.string.folder_new),
            onDismiss = { makes = false },
            onName = model::newFolder,
        )
    }
    state.opening?.let { name ->
        AlertDialog(
            onDismissRequest = {},
            confirmButton = { TextButton(model::stopOpening) { Text(stringResource(R.string.stop)) } },
            title = { Text(stringResource(R.string.folder_opening, name)) },
            text = { LinearProgressIndicator() },
        )
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun MenuItem(
    @StringRes words: Int,
    @DrawableRes icon: Int,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
    DropdownMenuItem(
        text = { Text(stringResource(words), color = color) },
        onClick = onClick,
        leadingIcon = { Symbol(icon, tint = color) },
    )
}

@Composable
private fun ItemRow(
    item: BrowseItem,
    model: FolderModel,
    onClick: () -> Unit,
    onSync: () -> Unit,
    carried: List<Carried>,
    onRun: (Long) -> Unit,
) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    var renames by remember { mutableStateOf(false) }
    var deletes by remember { mutableStateOf(false) }
    Row(
        title = item.name,
        icon = item.icon(),
        detail = itemDetail(context, item),
        tint =
            if (item.kind == ItemKind.FOLDER) {
                MaterialTheme.colorScheme.primary
            } else {
                MaterialTheme.colorScheme.onSurfaceVariant
            },
        onLongClick = { menu = true },
        onClick = onClick,
        trailing = {
            // The menu hangs from its button, not from the row.
            Box {
                SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                DropdownMenu(menu, { menu = false }) {
                    val leaves = carried.firstOrNull { it.path.isNotEmpty() }
                    if (item.kind == ItemKind.FOLDER) {
                        val by = carried.firstOrNull()
                        if (by == null) {
                            MenuItem(R.string.folder_sync, R.drawable.ic_sync) {
                                menu = false
                                onSync()
                            }
                        } else {
                            MenuItem(R.string.sync_now, R.drawable.ic_sync) {
                                menu = false
                                onRun(by.sync.sync.id)
                            }
                        }
                    }
                    if (leaves != null && !item.isFerryInternal) {
                        val out = item.mark == ItemMark.SKIPPED || item.mark == ItemMark.KEPT_NOT_SYNCING
                        MenuItem(
                            if (out) R.string.skipped_again else R.string.folder_dont_sync,
                            if (out) R.drawable.ic_visibility else R.drawable.ic_visibility_off,
                        ) {
                            menu = false
                            if (out) model.syncAgain(item, leaves) else model.dontSync(item, leaves)
                        }
                    }
                    MenuItem(
                        if (item.isFavourite) R.string.folder_unfavorite else R.string.folder_favorite,
                        if (item.isFavourite) R.drawable.ic_star_filled else R.drawable.ic_star,
                    ) {
                        menu = false
                        model.setFavorite(item, !item.isFavourite)
                    }
                    if (!item.isShare && !item.readOnly) {
                        MenuItem(R.string.rename, R.drawable.ic_edit) {
                            menu = false
                            renames = true
                        }
                        MenuItem(R.string.delete, R.drawable.ic_delete, destructive = true) {
                            menu = false
                            deletes = true
                        }
                    }
                }
            }
        },
    )
    if (renames) {
        NameDialog(
            stringResource(R.string.rename),
            stringResource(R.string.rename),
            item.name,
            onDismiss = { renames = false },
        ) { model.rename(item, it) }
    }
    if (deletes) {
        ConfirmDialog(
            title = stringResource(R.string.folder_delete_title, item.name),
            body = stringResource(R.string.folder_delete_body),
            confirm = stringResource(R.string.delete),
            destructive = true,
            onDismiss = { deletes = false },
        ) { model.delete(item) }
    }
}

private fun itemDetail(
    context: Context,
    item: BrowseItem,
): String {
    val parts = mutableListOf<String>()
    when {
        item.isShare -> parts += context.getString(R.string.folder_share)
        item.isDamaged -> parts += context.getString(R.string.folder_damaged)
        item.kind == ItemKind.FOLDER -> Unit
        else -> item.size?.let { parts += bytes(context, it) }
    }
    item.modifiedMs?.takeIf { it > 0 && !item.isShare }?.let { parts += date(context, it) }
    item.mark?.words()?.let { parts += context.getString(it) }
    return parts.joinToString(" · ").ifEmpty { context.getString(R.string.folder_kind) }
}

/** Synced says nothing: only what is not yet as it should be is worth a word in every row. */
@StringRes
private fun ItemMark.words(): Int? =
    when (this) {
        ItemMark.WAITING_TO_UPLOAD -> R.string.mark_waiting_up
        ItemMark.WAITING_TO_DOWNLOAD -> R.string.mark_waiting_down
        ItemMark.CONFLICT -> R.string.mark_conflict
        ItemMark.NOT_ON_THIS_DEVICE -> R.string.mark_not_here
        ItemMark.SKIPPED, ItemMark.KEPT_NOT_SYNCING -> R.string.mark_skipped
        else -> null
    }

@DrawableRes
fun BrowseItem.icon(): Int =
    if (isShare) {
        R.drawable.ic_folder_shared
    } else if (kind == ItemKind.FOLDER) {
        R.drawable.ic_folder
    } else {
        when (extension.lowercase()) {
            "jpg", "jpeg", "png", "gif", "heic", "webp", "avif", "bmp", "tiff", "svg" -> {
                R.drawable.ic_image
            }

            "mp4", "mov", "mkv", "avi", "webm", "m4v" -> {
                R.drawable.ic_movie
            }

            "mp3", "m4a", "flac", "wav", "ogg", "opus", "aac" -> {
                R.drawable.ic_music_note
            }

            "zip", "tar", "gz", "7z", "rar", "xz", "zst" -> {
                R.drawable.ic_folder_zip
            }

            "rs", "kt", "swift", "py", "js", "ts", "c", "h", "java", "sh", "json", "toml", "yaml", "yml" -> {
                R.drawable.ic_code
            }

            "txt", "md", "pdf", "doc", "docx", "odt", "rtf" -> {
                R.drawable.ic_description
            }

            else -> {
                R.drawable.ic_draft
            }
        }
    }

/** Opens a file in the app the person has for it. Whether there was one. */
private fun Context.show(
    file: File,
    extension: String,
): Boolean {
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.lowercase()) ?: "application/octet-stream"
    return try {
        val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
        startActivity(
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, type)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
        )
        true
    } catch (_: ActivityNotFoundException) {
        false
    }
}
