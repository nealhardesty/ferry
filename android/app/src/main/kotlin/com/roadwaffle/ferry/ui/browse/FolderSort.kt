package com.roadwaffle.ferry.ui.browse

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Symbol
import uniffi.ferry_ffi.BrowseSort
import uniffi.ferry_ffi.BrowseSortKey
import uniffi.ferry_ffi.FolderViewResolved
import uniffi.ferry_ffi.IconSize
import uniffi.ferry_ffi.ViewKind

/** The order after choosing [key]: the one in force turns round, and dates and sizes begin with the most (SPEC §17.4). */
fun BrowseSort.choosing(key: BrowseSortKey): BrowseSort =
    copy(
        key = key,
        descending =
            if (key == this.key) !descending else key == BrowseSortKey.DATE || key == BrowseSortKey.SIZE,
    )

private enum class SortChoice(
    val key: BrowseSortKey,
    @StringRes val words: Int,
) {
    NAME(BrowseSortKey.NAME, R.string.sort_name),
    DATE(BrowseSortKey.DATE, R.string.sort_date),
    SIZE(BrowseSortKey.SIZE, R.string.sort_size),
    KIND(BrowseSortKey.KIND, R.string.sort_kind),
}

private enum class ViewChoice(
    val view: ViewKind,
    @StringRes val words: Int,
) {
    LIST(ViewKind.LIST, R.string.view_list),
    ICONS(ViewKind.ICONS, R.string.view_icons),
    TREE(ViewKind.TREE, R.string.view_tree),
    SLIDESHOW(ViewKind.SLIDESHOW, R.string.view_slideshow),
}

private enum class SizeChoice(
    val size: IconSize,
    @StringRes val words: Int,
) {
    SMALL(IconSize.SMALL, R.string.icons_small),
    MEDIUM(IconSize.MEDIUM, R.string.icons_medium),
    LARGE(IconSize.LARGE, R.string.icons_large),
}

/** How a folder is shown. With icons, how large they are too. */
@Composable
fun ViewItems(
    view: FolderViewResolved,
    onView: (FolderViewResolved) -> Unit,
) = Column {
    MenuTitle(R.string.view_title)
    ViewChoice.entries.forEach { choice ->
        OneOfMenu(stringResource(choice.words), "view-${choice.name.lowercase()}", choice.view == view.view) {
            onView(view.copy(view = choice.view))
        }
    }
    if (view.view != ViewKind.ICONS) return@Column
    MenuTitle(R.string.icons_size)
    SizeChoice.entries.forEach { choice ->
        OneOfMenu(stringResource(choice.words), "icons-${choice.name.lowercase()}", choice.size == view.iconSize) {
            onView(view.copy(iconSize = choice.size))
        }
    }
}

@Composable
internal fun MenuTitle(
    @StringRes words: Int,
) {
    HorizontalDivider()
    Text(
        stringResource(words),
        Modifier.padding(start = 12.dp, top = 12.dp, bottom = 4.dp).semantics { heading() },
        color = MaterialTheme.colorScheme.primary,
        style = MaterialTheme.typography.labelLarge,
    )
}

@Composable
internal fun OneOfMenu(
    words: String,
    tag: String,
    chosen: Boolean,
    onClick: () -> Unit,
) = DropdownMenuItem(
    text = { Text(words) },
    onClick = onClick,
    modifier =
        Modifier.testTag(tag).semantics {
            role = Role.RadioButton
            selected = chosen
        },
    trailingIcon = if (chosen) ({ Symbol(R.drawable.ic_check) }) else null,
)

/** The end of a folder's menu. It stays open, so that the list can be seen to change behind it. */
@Composable
fun SortItems(
    sort: BrowseSort,
    onSort: (BrowseSort) -> Unit,
) = Column {
    MenuTitle(R.string.sort_by)
    SortChoice.entries.forEach { choice ->
        val chosen = sort.key == choice.key
        val direction = stringResource(if (sort.descending) R.string.sort_descending else R.string.sort_ascending)
        DropdownMenuItem(
            text = { Text(stringResource(choice.words)) },
            onClick = { onSort(sort.choosing(choice.key)) },
            modifier =
                Modifier.testTag("sort-${choice.name.lowercase()}").semantics {
                    role = Role.RadioButton
                    selected = chosen
                    if (chosen) stateDescription = direction
                },
            trailingIcon =
                if (chosen) {
                    { Symbol(R.drawable.ic_expand_more, Modifier.rotate(if (sort.descending) 0f else 180f)) }
                } else {
                    null
                },
        )
    }
    DropdownMenuItem(
        text = { Text(stringResource(R.string.sort_folders_first)) },
        onClick = { onSort(sort.copy(foldersFirst = !sort.foldersFirst)) },
        modifier =
            Modifier.testTag("sort-folders-first").semantics {
                role = Role.Checkbox
                toggleableState = ToggleableState(sort.foldersFirst)
            },
        trailingIcon = if (sort.foldersFirst) ({ Symbol(R.drawable.ic_check) }) else null,
    )
}
