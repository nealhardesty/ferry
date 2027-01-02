package com.roadwaffle.ferry.ui.browse

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Carried
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Thumbnails
import com.roadwaffle.ferry.ui.common.PointedMenu
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.editor.EditItem
import com.roadwaffle.ferry.ui.wide.Carrying
import com.roadwaffle.ferry.ui.wide.carried
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.IconSize
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemMark
import uniffi.ferry_ffi.RepoMark
import androidx.compose.foundation.layout.Row as LayoutRow

/** Never by colour alone: the mark is a word in the row. */
@StringRes
internal fun RepoMark.words(): Int =
    when (this) {
        RepoMark.CHANGED -> R.string.git_mark_changed
        RepoMark.NEW -> R.string.git_mark_new
        RepoMark.CONFLICTED -> R.string.mark_conflict
    }

@Composable
internal fun MenuItem(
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
internal fun CarryItem(
    @StringRes words: Int,
    to: String,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
) = DropdownMenuItem(
    text = { Text(stringResource(words, to), maxLines = 1, overflow = TextOverflow.Ellipsis) },
    onClick = onClick,
    leadingIcon = { Symbol(icon) },
)

/** One thing in a folder, and all that can be done with it: the same in a row and in a cell. */
internal class Shown(
    val item: BrowseItem,
    /** For a Google document or a Drive shortcut: opens it in the browser. */
    val onPage: (() -> Unit)?,
    val git: RepoMark?,
    val model: FolderModel,
    val onClick: () -> Unit,
    val carried: List<Carried>,
    /** What the menu of a folder says of syncing it. */
    val syncItems: @Composable (onDismiss: () -> Unit) -> Unit,
    /** Leaves it out of its syncs, or takes it back in. */
    val onSkip: (out: Boolean) -> Unit,
    val ticked: Boolean?,
    val onShare: () -> Unit,
    /** For something that is not here: opens it from where it is. */
    val onOpenSource: (() -> Unit)?,
    val sourceName: String,
    val onAct: (ActKind) -> Unit,
    /** The folder of the other pane, when this can go there. */
    val across: String?,
    val onAcross: (ActKind) -> Unit,
    /** Shows it in the other pane, which is made when there is none. */
    val onOther: (() -> Unit)?,
    val onCarry: () -> Carrying?,
    val onInfo: () -> Unit,
    /** Begins selecting, with this one ticked; `null` where it cannot be ticked. */
    val onSelect: (() -> Unit)?,
    val onDuplicate: () -> Unit,
    val onCompress: () -> Unit,
    val onExtract: () -> Unit,
    val onRename: () -> Unit,
    /** Where it was found, in the place of its size and date. */
    val where: String? = null,
    /** For what was found: the folder it is in. */
    val onFolder: (() -> Unit)? = null,
    /** Whether it may be a favorite: nothing in a vault can. */
    val favors: Boolean = true,
    /** Whether a sync is running on this very folder. */
    val syncing: Boolean = false,
    /** Whether the folder is known to hold a vault. */
    val vault: Boolean = false,
    /** Whether it is the one that Show in Folder led to. */
    val marked: Boolean = false,
) {
    /** Whether it can be renamed, moved away and deleted from here. */
    val isChangeable: Boolean get() = onOpenSource == null && !item.isShare && !item.readOnly
}

/** What Git says of it. */
@Composable
internal fun Shown.words(): String? = git?.let { stringResource(it.words()) }

@Composable
internal fun ItemRow(
    thumbnails: Thumbnails,
    shown: Shown,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val item = shown.item
    var menu by remember { mutableStateOf(false) }
    Row(
        title = item.name,
        icon = item.icon(),
        modifier =
            modifier
                .worked(shown) { menu = true }
                .carried(item.isCarried && shown.onPage == null) { shown.onCarry()?.also { menu = false } }
                .alpha(shown.strength),
        detail = shown.where ?: listOfNotNull(shown.words(), itemDetail(context, item)).joinToString(" · "),
        onLongClick = { if (shown.ticked == null) menu = true },
        onClick = shown.onClick,
        leading = { FileIcon(thumbnails, item) },
        trailing = {
            // The menu hangs from its button, not from the row.
            if (shown.ticked != null) {
                Checkbox(shown.ticked, onCheckedChange = null)
                return@Row
            }
            LayoutRow(verticalAlignment = Alignment.CenterVertically) {
                ItemSigns(shown)
                Box {
                    SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                    ItemMenu(shown, menu) { menu = false }
                }
            }
        },
        strong = shown.marked,
    )
}

/** What is not on this device is paler, in its place (SPEC §17.3). */
internal val Shown.strength: Float get() = if (item.source != null) PALE else 1f

internal const val PALE = 0.55f

/** What a folder is, or what goes on in it: a vault, a sync that is running. */
@Composable
internal fun ItemSigns(shown: Shown) {
    if (shown.vault) {
        Symbol(R.drawable.ic_lock, Modifier.size(SIGN), description = stringResource(R.string.folder_is_vault))
    }
    if (shown.syncing) {
        Symbol(
            R.drawable.ic_sync,
            Modifier.padding(start = 4.dp).size(SIGN),
            tint = MaterialTheme.colorScheme.primary,
            description = stringResource(R.string.folder_syncing),
        )
    }
}

private val SIGN = 18.dp

/** A picture with its name below. A long press has the menu that a row has at its end. */
@Composable
internal fun ItemCell(
    thumbnails: Thumbnails,
    shown: Shown,
    size: IconSize,
    /** On this device, where a sharper picture costs nothing to read. */
    near: Boolean,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val item = shown.item
    var menu by remember { mutableStateOf(false) }
    val says = shown.words() ?: cellDetail(context, item)
    Column(
        modifier
            .worked(shown) { menu = true }
            .carried(item.isCarried && shown.onPage == null) { shown.onCarry()?.also { menu = false } }
            .clip(RoundedCornerShape(12.dp))
            .combinedClickable(
                onLongClickLabel = stringResource(R.string.more),
                onLongClick = { if (shown.ticked == null) menu = true },
                onClick = shown.onClick,
            ).then(
                if (shown.ticked == true) {
                    Modifier.background(MaterialTheme.colorScheme.secondaryContainer)
                } else {
                    Modifier
                },
            ).padding(horizontal = 4.dp, vertical = 8.dp)
            .fillMaxWidth()
            .alpha(shown.strength),
        verticalArrangement = Arrangement.spacedBy(4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box {
            FileIcon(thumbnails, item, size.side, large = size == IconSize.LARGE || (near && size == IconSize.MEDIUM))
            if (shown.ticked != null) {
                Checkbox(
                    shown.ticked,
                    onCheckedChange = null,
                    Modifier
                        .align(Alignment.BottomEnd)
                        .padding(4.dp)
                        .background(MaterialTheme.colorScheme.surface, RoundedCornerShape(4.dp)),
                )
            }
            if (shown.vault || shown.syncing) {
                LayoutRow(
                    Modifier
                        .align(Alignment.TopEnd)
                        .background(MaterialTheme.colorScheme.surface, RoundedCornerShape(8.dp))
                        .padding(2.dp),
                ) { ItemSigns(shown) }
            }
            ItemMenu(shown, menu) { menu = false }
        }
        Text(
            item.name,
            fontWeight = FontWeight.Bold.takeIf { shown.marked },
            textAlign = TextAlign.Center,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodySmall,
        )
        if (says != null) {
            Text(
                says,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.labelSmall,
            )
        }
    }
}

/** How large a picture is in the Icons view, as on iPhone and iPad. */
internal val IconSize.side: Dp
    get() =
        when (this) {
            IconSize.SMALL -> 76.dp
            IconSize.MEDIUM -> 104.dp
            IconSize.LARGE -> 148.dp
        }

/** Leaves something out of its syncs, or takes it back in; the questions stand over every screen. */
internal fun Ferry.skip(
    item: BrowseItem,
    out: Boolean,
) {
    val isFolder = item.kind == ItemKind.FOLDER
    if (out) {
        skips.start(item.locationId, item.path, isFolder)
    } else {
        skips.again(item.locationId, item.path, isFolder)
    }
}

@Composable
internal fun BoxScope.ItemMenu(
    shown: Shown,
    open: Boolean,
    onDismiss: () -> Unit,
) {
    PointedMenu(open, onDismiss) { with(shown) { Items(onDismiss, onRename) } }
}

@Composable
private fun Shown.Items(
    onDismiss: () -> Unit,
    onRename: () -> Unit,
) {
    val leaves = carried.firstOrNull { it.path.isNotEmpty() }
    if (onFolder != null) {
        MenuItem(R.string.show_in_folder, R.drawable.ic_folder_open) {
            onDismiss()
            onFolder()
        }
    }
    if (onOpenSource != null) {
        // Not here, so there is nothing to rename, move or delete (SPEC §17.3).
        DropdownMenuItem(
            text = { Text(stringResource(R.string.folder_open_from, sourceName)) },
            onClick = {
                onDismiss()
                onOpenSource()
            },
            leadingIcon = { Symbol(R.drawable.ic_folder_open) },
        )
        if (leaves != null) {
            MenuItem(R.string.skipped_again, R.drawable.ic_visibility) {
                onDismiss()
                onSkip(false)
            }
        }
        MenuItem(R.string.info, R.drawable.ic_info) {
            onDismiss()
            onInfo()
        }
        return
    }
    if (onSelect != null) {
        MenuItem(R.string.select, R.drawable.ic_select_all) {
            onDismiss()
            onSelect()
        }
    }
    if (onOther != null) {
        MenuItem(R.string.pane_open_other, R.drawable.ic_splitscreen_side) {
            onDismiss()
            onOther()
        }
    }
    if (onPage == null) EditItem(item, onDismiss)
    if (item.kind == ItemKind.FOLDER) syncItems(onDismiss)
    if (onPage != null) {
        MenuItem(R.string.drive_open_browser, R.drawable.ic_open_in_new) {
            onDismiss()
            onPage()
        }
    }
    if (leaves != null && !item.isFerryInternal && onPage == null) {
        val out = item.mark == ItemMark.SKIPPED || item.mark == ItemMark.KEPT_NOT_SYNCING
        MenuItem(
            if (out) R.string.skipped_again else R.string.folder_dont_sync,
            if (out) R.drawable.ic_visibility else R.drawable.ic_visibility_off,
        ) {
            onDismiss()
            onSkip(!out)
        }
    }
    if (favors) {
        MenuItem(
            if (item.isFavourite) R.string.folder_unfavorite else R.string.folder_favorite,
            if (item.isFavourite) R.drawable.ic_star_filled else R.drawable.ic_star,
        ) {
            onDismiss()
            model.setFavorite(item, !item.isFavourite)
        }
    }
    if (item.isReadable && item.kind == ItemKind.FILE) {
        MenuItem(R.string.share, R.drawable.ic_share) {
            onDismiss()
            onShare()
        }
    }
    if (across != null && item.isCarried && onPage == null) {
        CarryItem(R.string.pane_copy_to, across, R.drawable.ic_content_copy) {
            onDismiss()
            onAcross(ActKind.COPY)
        }
        if (!item.readOnly) {
            CarryItem(R.string.pane_move_to, across, R.drawable.ic_drive_file_move) {
                onDismiss()
                onAcross(ActKind.MOVE)
            }
        }
    }
    if (item.isReadable && !item.isShare && onPage == null) {
        MenuItem(R.string.copy_to, R.drawable.ic_content_copy) {
            onDismiss()
            onAct(ActKind.COPY)
        }
    }
    if (item.isCarried && !item.readOnly && onPage == null) {
        MenuItem(R.string.duplicate, R.drawable.ic_content_copy) {
            onDismiss()
            onDuplicate()
        }
        if (item.kind == ItemKind.FILE && isZip(item.path)) {
            MenuItem(R.string.extract, R.drawable.ic_folder_zip) {
                onDismiss()
                onExtract()
            }
        }
        MenuItem(R.string.compress, R.drawable.ic_folder_zip) {
            onDismiss()
            onCompress()
        }
    }
    MenuItem(R.string.info, R.drawable.ic_info) {
        onDismiss()
        onInfo()
    }
    if (!item.isShare && !item.readOnly) {
        if (item.isReadable && onPage == null) {
            MenuItem(R.string.move_to, R.drawable.ic_drive_file_move) {
                onDismiss()
                onAct(ActKind.MOVE)
            }
        }
        MenuItem(R.string.rename, R.drawable.ic_edit) {
            onDismiss()
            onRename()
        }
        MenuItem(R.string.delete, R.drawable.ic_delete, destructive = true) {
            onDismiss()
            onAct(ActKind.DELETE)
        }
    }
}

/** A file cut short in a vault is not whole, and nothing that would read it is offered: rename and delete only. */
internal val BrowseItem.isReadable: Boolean get() = !isDamaged

/** Whether it can be taken somewhere: not a whole share, and not what is not on this device. */
internal val BrowseItem.isCarried: Boolean get() = isReadable && !isShare && source == null && !isFerryInternal

internal fun itemDetail(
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

/** Below a name there is room for one thing: what is not as it should be, or the size. */
private fun cellDetail(
    context: Context,
    item: BrowseItem,
): String? {
    val mark = item.mark?.words()
    return when {
        item.isShare -> context.getString(R.string.folder_share)
        item.isDamaged -> context.getString(R.string.folder_damaged)
        mark != null -> context.getString(mark)
        item.kind == ItemKind.FOLDER -> null
        else -> item.size?.let { bytes(context, it) }
    }
}

/** Synced says nothing: only what is not yet as it should be is worth a word in every row. */
@StringRes
internal fun ItemMark.words(): Int? =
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
        symbolOf(path)
    }

/** The symbol of a file's kind, by the end of its name. */
@DrawableRes
fun symbolOf(path: String): Int =
    when (path.substringAfterLast('/').substringAfterLast('.', "").lowercase()) {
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
