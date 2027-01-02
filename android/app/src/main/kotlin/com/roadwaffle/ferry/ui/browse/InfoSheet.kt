package com.roadwaffle.ferry.ui.browse

import android.content.ClipData
import android.content.Context
import android.text.format.DateUtils
import android.webkit.MimeTypeMap
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemMark
import uniffi.ferry_ffi.SelectionSize
import uniffi.ferry_ffi.StorageUsage

/** Get Info (SPEC §17.1): size, date, kind, how it is synced, the full path with copy, a checksum on request. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun InfoSheet(
    ferry: Ferry,
    item: BrowseItem,
    onDismiss: () -> Unit,
) = Sheet(onDismiss) {
    val context = LocalContext.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val place = places.name(item.locationId)
    val measured by produceState<SelectionSize?>(null, item.path) {
        // A share is not added up: it can hold millions of files.
        if (item.kind == ItemKind.FOLDER && !item.isShare) {
            quietly { value = ferry.core.measure(item.locationId, listOf(item.path)) }
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp).testTag("info")) {
        Row(
            Modifier.padding(horizontal = 16.dp).semantics(mergeDescendants = true) {},
            Arrangement.spacedBy(16.dp),
            Alignment.CenterVertically,
        ) {
            FileIcon(ferry.thumbnails, item, 56.dp)
            Column {
                SelectionContainer { Text(item.name, style = MaterialTheme.typography.titleMedium) }
                Text(kindWords(LocalContext.current, item), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (!item.isShare) {
            if (item.kind == ItemKind.FOLDER) {
                val size = measured
                Fact(R.string.info_size, size?.let { bytes(context, it.bytes) })
                if (size != null) {
                    val files = size.files.toInt()
                    // The folder itself is counted too.
                    val folders = (size.folders.toInt() - 1).coerceAtLeast(0)
                    Fact(
                        R.string.info_contains,
                        pluralStringResource(R.plurals.info_files, files, files) + ", " +
                            pluralStringResource(R.plurals.info_folders, folders, folders),
                    )
                }
            } else {
                Fact(R.string.info_size, item.size?.let { bytes(context, it) } ?: "—")
            }
        }
        if (item.isShare) Room(ferry, item)
        item.modifiedMs?.takeIf { it > 0 }?.let {
            val how = DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_SHOW_TIME
            Fact(R.string.info_modified, DateUtils.formatDateTime(context, it, how))
        }
        Fact(R.string.info_location, place)
        if (item.isDamaged) {
            Fact(R.string.info_condition, stringResource(R.string.folder_damaged))
            Note(stringResource(R.string.info_damaged_note))
        }
        if (item.readOnly) Fact(R.string.info_access, stringResource(R.string.info_read_only))
        item.mark?.let { mark ->
            val words = if (mark == ItemMark.SYNCED) R.string.info_synced else mark.words()
            words?.let { Fact(R.string.info_sync, stringResource(it)) }
        }
        Note(whereWords(ferry, places, item))
        Path(if (item.path.isEmpty()) place else "$place/${item.path}")
        if (item.kind == ItemKind.FILE && item.isReadable) Checksum(ferry, item)
    }
}

/** How full a share is, when its server says. */
@Composable
private fun Room(
    ferry: Ferry,
    item: BrowseItem,
) {
    val context = LocalContext.current
    val room by produceState<StorageUsage?>(null, item.path) {
        quietly { value = ferry.core.locationUsageAt(item.locationId, item.path) }
    }
    room?.used?.let { Fact(R.string.info_used, bytes(context, it)) }
    room?.available?.let { Fact(R.string.info_available, bytes(context, it)) }
}

/** Who else can see it, in a sentence. */
@Composable
private fun whereWords(
    ferry: Ferry,
    places: PlacesState,
    item: BrowseItem,
): String {
    val location = places.location(item.locationId)
    return stringResource(
        when {
            location == null || !places.mayRemember(item.locationId) -> R.string.where_vault
            location.connectionId != null -> R.string.where_server
            ferry.places.isHiddenFromOthers(location) -> R.string.where_hidden
            places.isOnCard(item.locationId) -> R.string.where_card
            else -> R.string.where_device
        },
    )
}

/** "PNG image", "Folder": what a thing is, in words. */
internal fun kindWords(
    context: Context,
    item: BrowseItem,
): String {
    if (item.isShare) return context.getString(R.string.folder_share)
    if (item.kind == ItemKind.FOLDER) return context.getString(R.string.folder_kind)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(item.extension.lowercase())
    val group =
        when (type?.substringBefore('/')) {
            "image" -> R.string.kind_image
            "video" -> R.string.kind_video
            "audio" -> R.string.kind_audio
            "text" -> R.string.kind_text
            else -> R.string.kind_file
        }
    val ending = item.extension.uppercase()
    val words = context.getString(group)
    return if (ending.isEmpty()) words else context.getString(R.string.kind_named, ending, words)
}

@Composable
private fun Fact(
    name: Int,
    value: String?,
) = Row(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp).semantics(mergeDescendants = true) {},
    Arrangement.spacedBy(16.dp),
    Alignment.CenterVertically,
) {
    Text(stringResource(name), Modifier.weight(1f))
    if (value == null) {
        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
    } else {
        Text(value, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Path(path: String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    SectionTitle(R.string.info_path)
    SelectionContainer(Modifier.padding(horizontal = 16.dp)) {
        Text(path, Modifier.testTag("info-path"), fontFamily = FontFamily.Monospace)
    }
    TextButton(
        { scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", path))) } },
        Modifier.padding(horizontal = 4.dp),
    ) { Text(stringResource(R.string.info_copy_path)) }
}

@Composable
private fun Checksum(
    ferry: Ferry,
    item: BrowseItem,
) {
    // It ends with the sheet: reading a whole file is not for somebody who has left.
    val scope = rememberCoroutineScope()
    var sum by remember { mutableStateOf<String?>(null) }
    var works by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    SectionTitle(R.string.info_checksum)
    val found = sum
    when {
        found != null -> {
            SelectionContainer(Modifier.padding(horizontal = 16.dp)) {
                Text(
                    found,
                    Modifier.testTag("checksum"),
                    fontFamily = FontFamily.Monospace,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }

        works -> {
            CircularProgressIndicator(Modifier.padding(16.dp).size(24.dp), strokeWidth = 2.dp)
        }

        else -> {
            TextButton({
                works = true
                problem = null
                scope.launch {
                    try {
                        sum = ferry.core.checksum(item.locationId, item.path)
                    } catch (error: Exception) {
                        if (error.isCancelled()) throw error
                        problem = error.problem()
                    } finally {
                        works = false
                    }
                }
            }, Modifier.padding(horizontal = 4.dp)) { Text(stringResource(R.string.info_calculate)) }
        }
    }
    problem?.let { ProblemRow(it) }
}
