package com.roadwaffle.ferry.ui.browse

import android.content.ClipData
import android.os.Build
import android.view.HapticFeedbackConstants
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.crumbs
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import com.roadwaffle.ferry.ui.wide.Arrangement as PaneArrangement

/** Whether a folder has so little height that the path's line would cost a row of files. */
@Composable
internal fun isShort(): Boolean {
    val height =
        with(LocalDensity.current) {
            LocalWindowInfo.current.containerSize.height
                .toDp()
        }
    val panes = if (LocalShell.current.arrangement == PaneArrangement.STACKED) 2 else 1
    return height / panes < SHORT
}

private val SHORT = 480.dp

private fun PlacesState.title(
    locationId: Long,
    path: String,
) = if (path.isEmpty()) name(locationId) else lastName(path)

/** The whole path as it is copied: "NAS/Photos/2026". */
private fun PlacesState.fullPath(
    locationId: Long,
    path: String,
) = if (path.isEmpty()) name(locationId) else "${name(locationId)}/$path"

/** Copies words, and says so where the system does not. */
@Composable
private fun rememberCopier(): (String) -> Unit {
    val clipboard = LocalClipboard.current
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    return { words ->
        scope.launch {
            clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words)))
            view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                Toast.makeText(context, R.string.path_copied, Toast.LENGTH_SHORT).show()
            }
        }
    }
}

/** The way from the location down to this folder. A tap on a part goes there; a long press copies all of it (SPEC §16.2). */
@Composable
internal fun PathBar(
    places: PlacesState,
    locationId: Long,
    path: String,
    onAbove: (String) -> Unit,
) {
    val copy = rememberCopier()
    val full = places.fullPath(locationId, path)
    val scroll = rememberScrollState()
    // A long way begins at its end: where the person is, and what is just above.
    LaunchedEffect(path, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    val words = stringResource(R.string.info_path)
    Row(
        Modifier
            .fillMaxWidth()
            .horizontalScroll(scroll)
            .padding(horizontal = 8.dp)
            .semantics { contentDescription = words }
            .testTag("path"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for ((index, folder) in crumbs(path).withIndex()) {
            val here = folder == path
            if (index > 0) {
                Symbol(
                    R.drawable.ic_chevron_right,
                    Modifier.size(16.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Box(
                Modifier
                    .combinedClickable(
                        onLongClickLabel = stringResource(R.string.info_copy_path),
                        onLongClick = { copy(full) },
                        onClick = { if (!here) onAbove(folder) },
                    ).heightIn(min = 40.dp)
                    .padding(horizontal = 8.dp),
                Alignment.Center,
            ) {
                Text(
                    places.title(locationId, folder),
                    color =
                        if (here) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = if (here) FontWeight.SemiBold else null,
                    maxLines = 1,
                )
            }
        }
    }
}

/** The folder's name. Where there is no room for the path's line, the folders above are behind it. */
@Composable
internal fun FolderTitle(
    places: PlacesState,
    locationId: Long,
    path: String,
    holdsPath: Boolean,
    onAbove: (String) -> Unit,
) {
    val name = places.title(locationId, path)
    if (path.isEmpty() || !holdsPath) return Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis)
    var opens by remember { mutableStateOf(false) }
    val copy = rememberCopier()
    Box {
        Row(
            Modifier.clickable(onClickLabel = stringResource(R.string.folder_above)) { opens = true },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(name, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Symbol(R.drawable.ic_expand_more, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(opens, { opens = false }) {
            // The nearest first.
            for (above in crumbs(path).dropLast(1).reversed()) {
                DropdownMenuItem(
                    { Text(places.title(locationId, above)) },
                    {
                        opens = false
                        onAbove(above)
                    },
                    leadingIcon = { Symbol(R.drawable.ic_folder) },
                )
            }
            DropdownMenuItem(
                { Text(stringResource(R.string.info_copy_path)) },
                {
                    opens = false
                    copy(places.fullPath(locationId, path))
                },
                leadingIcon = { Symbol(R.drawable.ic_content_copy) },
            )
        }
    }
}

/** Why what is listed is from last time, and the way on (SPEC §16.4, "Offline"). */
@Composable
internal fun OldContents(
    problem: Problem,
    onRetry: () -> Unit,
    /** The way on that a refused sign-in has. */
    signIn: @Composable () -> Unit,
) = Surface(
    Modifier
        .fillMaxWidth()
        .padding(horizontal = 12.dp, vertical = 4.dp)
        .semantics { liveRegion = LiveRegionMode.Polite }
        .testTag("old-contents"),
    shape = MaterialTheme.shapes.medium,
    color = MaterialTheme.colorScheme.surfaceContainerHigh,
) {
    Column(Modifier.padding(vertical = 4.dp)) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(vertical = 4.dp)) {
                Text(stringResource(problem.headline), style = MaterialTheme.typography.titleSmall)
                Text(
                    stringResource(R.string.folder_last_time),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            TextButton(onRetry) { Text(stringResource(R.string.try_again)) }
        }
        // Signing in again helps for a week only, unless the person knows why Google ended it.
        if (problem.headline == R.string.drive_fault_expired) Note(stringResource(problem.advice))
        signIn()
    }
}

/** How much is here, under the last of it: what there is, what is hidden, the room left, and whether it can change. */
@Composable
internal fun FolderFoot(
    state: FolderState,
    onlyShares: Boolean,
) {
    val context = LocalContext.current
    val count = state.items.size
    val parts =
        listOfNotNull(
            pluralStringResource(if (onlyShares) R.plurals.folder_shares else R.plurals.folder_items, count, count),
            state.hidden.takeIf { it > 0 }?.let { stringResource(R.string.folder_hidden_count, it) },
            state.free?.let { stringResource(R.string.folder_available, bytes(context, it)) },
            if (state.writable) null else stringResource(R.string.folder_read_only),
        )
    Text(
        parts.joinToString(" · "),
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp).testTag("folder-foot"),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodySmall,
    )
}
