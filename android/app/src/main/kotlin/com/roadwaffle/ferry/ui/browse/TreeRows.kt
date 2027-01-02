package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Thumbnails
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.LocalPaneWidth
import com.roadwaffle.ferry.ui.wide.carried
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import uniffi.ferry_ffi.ItemKind

/** Whether a row has columns for kind, date and size: only where a name still has room beside them. */
@Composable
@ReadOnlyComposable
internal fun hasColumns(): Boolean = LocalPaneWidth.current >= COLUMNS_FROM && !isLargeText()

/** At the largest text sizes width is what names need. */
@Composable
@ReadOnlyComposable
private fun isLargeText() = LocalDensity.current.fontScale >= LARGE_TEXT

private const val LARGE_TEXT = 1.5f
private val COLUMNS_FROM = 640.dp
private val KIND = 130.dp
private val DATE = 130.dp
private val SIZE = 84.dp
private val BUTTON = 48.dp
private val TURNS = 40.dp

/** How far a row is set in: never by more than eight levels, so that a deep tree pushes no name off a phone. */
@Composable
@ReadOnlyComposable
private fun inset(depth: Int): Dp = (if (isLargeText()) 10.dp else 18.dp) * minOf(depth, DEEPEST)

private const val DEEPEST = 8

/** The lines of a tree, in the list a folder always has. */
internal fun LazyGridScope.treeLines(
    lines: List<TreeLine>,
    tree: FolderTree,
    row: @Composable (TreeLine.Item) -> Unit,
) = items(lines, key = { it.key }, contentType = { it::class }) { line ->
    when (line) {
        is TreeLine.Item -> {
            row(line)
        }

        is TreeLine.More -> {
            ShowMore(line) { tree.more(line.parent) }
        }

        is TreeLine.Failed -> {
            NotListed(line) { tree.reload(line.parent, uniffi.ferry_ffi.BrowseMode.REFRESH) }
        }

        is TreeLine.Empty -> {
            Beneath(
                line.depth,
                Modifier.testTag("tree-empty"),
            ) { Small(stringResource(R.string.tree_empty)) }
        }
    }
}

/** What stands under an open folder and is no file, where its files' names begin. */
@Composable
private fun Beneath(
    depth: Int,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) = Box(
    modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 4.dp + inset(depth) + TURNS, end = 16.dp),
    Alignment.CenterStart,
) { content() }

@Composable
private fun Small(text: String) =
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)

@Composable
private fun ShowMore(
    line: TreeLine.More,
    onMore: () -> Unit,
) = Beneath(line.depth) {
    TextButton(onMore, Modifier.testTag("tree-more")) {
        Text(pluralStringResource(R.plurals.tree_more, line.left, line.left))
    }
}

/** A folder that could not be listed says so in its place, and the rest of the tree stands. */
@Composable
private fun NotListed(
    line: TreeLine.Failed,
    onRetry: () -> Unit,
) = Beneath(line.depth, Modifier.testTag("tree-failed")) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Symbol(R.drawable.ic_error, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.error)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 8.dp)) {
            Text(stringResource(line.problem.headline), style = MaterialTheme.typography.bodyMedium)
            Small(stringResource(line.problem.advice))
        }
        TextButton(onRetry) { Text(stringResource(R.string.try_again)) }
    }
}

/** The names of the columns. A screen reader hears each value with its row, and needs them not. */
@Composable
internal fun TreeColumns() =
    Column(Modifier.clearAndSetSemantics {}) {
        Row(
            Modifier.fillMaxWidth().padding(start = 4.dp + TURNS, end = 4.dp, top = 8.dp, bottom = 8.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            @Composable
            fun Name(
                words: Int,
                modifier: Modifier,
                align: TextAlign = TextAlign.Start,
            ) = Text(
                stringResource(words),
                modifier,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = align,
                style = MaterialTheme.typography.labelMedium,
            )
            Name(R.string.sort_name, Modifier.weight(1f))
            Name(R.string.sort_kind, Modifier.width(KIND))
            Name(R.string.tree_changed, Modifier.width(DATE))
            Name(R.string.sort_size, Modifier.width(SIZE), TextAlign.End)
            Spacer(Modifier.width(BUTTON))
        }
        HorizontalDivider()
    }

/** One file or folder of the tree: set in by its depth, and with a button that opens a folder in its place. */
@Composable
internal fun TreeRow(
    thumbnails: Thumbnails,
    shown: Shown,
    line: TreeLine.Item,
    /** While things are ticked, only what is at the top of the folder can be (SPEC §17.4). */
    selecting: Boolean,
    onToggle: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val item = shown.item
    val columns = hasColumns()
    var menu by remember { mutableStateOf(false) }
    val opens = item.opensInPlace
    val level = if (line.depth > 0) stringResource(R.string.tree_level, line.depth + 1) else null
    val out = selecting && shown.ticked == null
    Row(
        modifier
            .worked(shown, works = !out) { menu = true }
            .carried(item.isCarried && shown.onPage == null && !out) { shown.onCarry()?.also { menu = false } }
            .combinedClickable(
                enabled = !out,
                onLongClickLabel = stringResource(R.string.more),
                onLongClick = { if (shown.ticked == null) menu = true },
                onClick = shown.onClick,
            ).semantics {
                level?.let { stateDescription = it }
                if (opens && !line.open) {
                    expand {
                        onToggle()
                        true
                    }
                }
                if (opens && line.open) {
                    collapse {
                        onToggle()
                        true
                    }
                }
            }
            // What is not on this device is paler, in its place (SPEC §17.3).
            .alpha(if (item.source != null || out) PALE else 1f)
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .padding(start = 4.dp + inset(line.depth), end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(TURNS, 48.dp), Alignment.Center) { if (opens) Turn(line, item.name, onToggle) }
        FileIcon(thumbnails, item, 32.dp)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 6.dp)) {
            Text(
                item.name,
                fontWeight = FontWeight.Bold.takeIf { shown.marked },
                maxLines =
                    if (isLargeText()) {
                        4
                    } else if (columns) {
                        1
                    } else {
                        2
                    },
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyLarge,
            )
            val marks = item.mark?.words()?.let { stringResource(it) }
            val detail = if (columns) marks else itemDetail(context, item)
            listOfNotNull(shown.words(), detail).joinToString(" · ").takeIf { it.isNotEmpty() }?.let { Small(it) }
        }
        ItemSigns(shown)
        if (columns) Values(shown)
        if (shown.ticked != null) {
            Box(Modifier.size(BUTTON), Alignment.Center) { Checkbox(shown.ticked, onCheckedChange = null) }
        } else {
            Box(Modifier.width(BUTTON)) {
                if (!out) SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                ItemMenu(shown, menu) { menu = false }
            }
        }
    }
}

@Composable
private fun Turn(
    line: TreeLine.Item,
    name: String,
    onToggle: () -> Unit,
) = IconButton(onToggle) {
    if (line.loading) {
        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        return@IconButton
    }
    val down = if (androidx.compose.ui.platform.LocalLayoutDirection.current == LayoutDirection.Rtl) -90f else 90f
    Symbol(
        R.drawable.ic_chevron_right,
        Modifier.rotate(if (line.open) down else 0f),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        description = stringResource(if (line.open) R.string.tree_close else R.string.tree_open, name),
    )
}

@Composable
private fun Values(shown: Shown) {
    val context = LocalContext.current
    val item = shown.item

    @Composable
    fun Value(
        text: String,
        width: Dp,
        align: TextAlign = TextAlign.Start,
    ) = Text(
        text,
        Modifier.padding(end = 12.dp).width(width),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        textAlign = align,
        style = MaterialTheme.typography.bodyMedium,
    )
    Value(if (item.isDamaged) stringResource(R.string.folder_damaged) else kindWords(context, item), KIND)
    Value(
        item.modifiedMs
            ?.takeIf { it > 0 && !item.isShare }
            ?.let { date(context, it) }
            .orEmpty(),
        DATE,
    )
    val size = item.size?.takeIf { item.kind != ItemKind.FOLDER && !item.isDamaged }
    Value(size?.let { bytes(context, it) }.orEmpty(), SIZE, TextAlign.End)
}
