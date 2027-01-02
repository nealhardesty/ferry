package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.rightClick
import com.roadwaffle.ferry.words.GitWords.icon
import com.roadwaffle.ferry.words.GitWords.words
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.RepoChangeKind

/** Names, addresses and branches are typed as they are: nothing corrects or capitalises them. */
internal fun plainKeys(type: KeyboardType = KeyboardType.Text) =
    KeyboardOptions(
        capitalization = KeyboardCapitalization.None,
        autoCorrectEnabled = false,
        keyboardType = type,
    )

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GitBar(
    title: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit = {},
) = TopAppBar(
    title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
    navigationIcon = { BackButton(onBack) },
    actions = actions,
)

@Composable
internal fun GitField(
    label: Int,
    value: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    type: KeyboardType = KeyboardType.Text,
    /** What is used while nothing is typed, seen without a tap into the field. */
    usual: String? = null,
    onChange: (String) -> Unit,
) = OutlinedTextField(
    value,
    onChange,
    modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    label = { Text(stringResource(label)) },
    placeholder = placeholder?.let { { Text(it) } },
    supportingText =
        usual?.takeIf { value.isBlank() && it.isNotBlank() }?.let {
            { Text(stringResource(R.string.git_used_now, it)) }
        },
    keyboardOptions = plainKeys(type),
    singleLine = true,
)

/** One changed file, in a working copy, a commit or a pull request. */
data class FileChange(
    val path: String,
    val oldPath: String?,
    val kind: RepoChangeKind,
    val added: Int? = null,
    val removed: Int? = null,
)

/** Its name, the folder it is in, and what happened to it: in words, with a symbol beside them. */
@Composable
internal fun FileChangeRow(
    change: FileChange,
    modifier: Modifier = Modifier,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    onMenu: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    val detail =
        listOfNotNull(
            stringResource(change.kind.words()),
            change.oldPath?.let { stringResource(R.string.git_was, it) },
            parentPath(change.path).ifEmpty { null },
        ).joinToString(" · ")
    ListItem(
        modifier =
            modifier
                .then(if (onMenu == null) Modifier else Modifier.rightClick(onMenu = onMenu))
                .combinedClickable(onLongClick = onMenu, onClick = onClick),
        supportingContent = { Text(detail) },
        leadingContent =
            leading ?: {
                Symbol(
                    change.kind.icon(),
                    tint =
                        if (change.kind == RepoChangeKind.CONFLICTED) {
                            MaterialTheme.colorScheme.error
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                )
            },
        trailingContent = trailing ?: { LineCounts(change) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    ) { Text(lastName(change.path)) }
}

@Composable
private fun LineCounts(change: FileChange) {
    val added = change.added ?: return
    val removed = change.removed ?: return
    if (added + removed == 0) return
    val resources = LocalResources.current
    val spoken = resources.getString(R.string.git_lines, added, removed)
    Text(
        "+$added \u2212$removed",
        Modifier.semantics { contentDescription = spoken },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall,
    )
}

/** A quiet sentence for a list with nothing in it. */
@Composable
internal fun Nothing(
    title: Int,
    body: Int?,
    modifier: Modifier = Modifier,
) = Column(modifier.fillMaxWidth().padding(32.dp)) {
    Text(stringResource(title), style = MaterialTheme.typography.titleMedium)
    if (body != null) {
        Text(
            stringResource(body),
            Modifier.padding(top = 8.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
