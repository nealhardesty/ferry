package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.FileIcon
import com.roadwaffle.ferry.ui.browse.rememberPathOpener
import com.roadwaffle.ferry.ui.browse.symbolOf
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.viewers.plainText
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.choices
import com.roadwaffle.ferry.words.consequence
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.isComparableText
import com.roadwaffle.ferry.words.isText
import com.roadwaffle.ferry.words.newer
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncSide

/** What can be seen of a version at a glance: the file, for its picture, and how a text begins. */
internal data class Glance(
    val item: BrowseItem? = null,
    val begins: String? = null,
)

private const val PAGE = 1000u
private const val HEAD = 2048uL
private const val HEAD_LINES = 8
private const val HEAD_WIDTH = 200

/** The file at a path as its folder lists it now, or `null` when it is not there. */
internal suspend fun CoreInterface.fileAt(
    locationId: Long,
    path: String,
): BrowseItem? {
    var offset: UInt? = 0u
    var mode = BrowseMode.REFRESH
    while (offset != null) {
        val page = browse(BrowseRequest(locationId, parentPath(path), null, true, mode, offset, PAGE))
        page.items.firstOrNull { it.path == path && it.kind != ItemKind.FOLDER }?.let { return it }
        offset = page.nextOffset
        mode = BrowseMode.CACHE_ONLY
    }
    return null
}

/** The first lines of a text. A character that the end of what was read cuts in two is left out. */
internal fun beginning(bytes: ByteArray): String? =
    plainText(bytes.copyOf(wholeCharacters(bytes)))
        ?.lineSequence()
        ?.take(HEAD_LINES)
        ?.joinToString("\n") { it.take(HEAD_WIDTH) }
        ?.takeIf { it.isNotBlank() }

/** How many bytes there are up to a UTF-8 character that begins at the end and is not all there. */
private fun wholeCharacters(bytes: ByteArray): Int {
    val last =
        (1..3).firstOrNull { it <= bytes.size && bytes[bytes.size - it].toInt() and 0xC0 != 0x80 }
            ?: return bytes.size
    val first = bytes[bytes.size - last].toInt() and 0xFF
    val long =
        when {
            first >= 0xF0 -> 4
            first >= 0xE0 -> 3
            first >= 0xC0 -> 2
            else -> 1
        }
    return if (long > last) bytes.size - last else bytes.size
}

/** One conflict, looked at closely (SPEC §6.7): what is in each version, the answers, and a text line by line. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConflictScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onView: (Long, String) -> Unit,
    onFolder: (Long, String) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                ferry.core.conflict(id)
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val removed = stringResource(R.string.place_removed)
    val decide = rememberDecide(ferry, model, syncs, onBack)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.conflict_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val conflict = state.value
        val modifier = Modifier.padding(padding)
        when {
            conflict == null -> {
                state.problem?.let { ProblemRow(it, modifier) } ?: Waiting(modifier)
            }

            !conflict.open -> {
                EmptyState(
                    R.drawable.ic_check,
                    stringResource(R.string.conflict_resolved),
                    stringResource(R.string.conflict_resolved_body),
                    modifier,
                )
            }

            else -> {
                Look(
                    ferry,
                    conflict,
                    places.names(conflict, removed),
                    syncs.settings(conflict.syncId),
                    syncs.isSkipping(conflict),
                    enabled = !state.working,
                    onOpen = rememberPathOpener(ferry, onView, onFolder),
                    onFolder = onFolder,
                    modifier = modifier,
                ) { decide(conflict, it) }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun Look(
    ferry: Ferry,
    conflict: ConflictRecord,
    names: SideNames,
    sync: SyncDraft?,
    skipping: Boolean,
    enabled: Boolean,
    onOpen: (Long, String) -> Unit,
    onFolder: (Long, String) -> Unit,
    modifier: Modifier,
    onChoose: (ConflictChoice) -> Unit,
) {
    var glances by remember { mutableStateOf<Map<SyncSide, Glance>>(emptyMap()) }
    var compared by remember { mutableStateOf<Compared>(Compared.Working) }
    var tries by remember { mutableIntStateOf(0) }
    // Each on its own: a server that is away keeps nobody from seeing what is here.
    SyncSide.entries.forEach { side ->
        val version = conflict.version(side)
        LaunchedEffect(side, version) {
            if (version.size == null) return@LaunchedEffect
            quietly {
                val item = ferry.core.fileAt(conflict.location(side), conflict.path)
                glances = glances + (side to Glance(item))
                if (item == null || version.size == 0uL || !isText(conflict.path)) return@quietly
                val head = ferry.core.readRange(conflict.location(side), conflict.path, 0u, HEAD)
                glances = glances + (side to Glance(item, beginning(head)))
            }
        }
    }
    val comparable = conflict.isComparableText()
    LaunchedEffect(conflict.hub, conflict.target, tries) {
        if (!comparable) return@LaunchedEffect
        compared = Compared.Working
        compared =
            try {
                Compared.Done(ferry.core.compareConflict(conflict.id, WHOLE_FILE))
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                Compared.Failed(error.problem())
            }
    }
    val twoColumns = hasRoomFor(TWO_COLUMNS)
    var opened by remember(compared) { mutableStateOf(emptySet<Int>()) }
    val rows =
        remember(compared, opened, twoColumns) {
            (compared as? Compared.Done)?.let { compareRows(it.lines, opened, twoColumns) }.orEmpty()
        }
    val context = LocalContext.current
    LazyColumn(modifier.testTag("conflict"), contentPadding = readable(WIDEST)) {
        item {
            ConflictHead(conflict, names)
            if (skipping) SkippingNote()
            TwoVersions { side, room ->
                val place = names.of(side)
                val glance = glances[side]
                VersionTile(
                    conflict,
                    side,
                    place,
                    conflict.newer() == side,
                    room,
                    look = { Inside(ferry, conflict, side, glance) },
                ) {
                    Column {
                        if (glance?.item != null && (conflict.version(side).size ?: 0u) > 0u) {
                            OpenVersion(place) { onOpen(conflict.location(side), conflict.path) }
                        }
                        TextButton(
                            { onFolder(conflict.location(side), parentPath(conflict.path)) },
                            Modifier.inLine(),
                        ) {
                            Text(stringResource(R.string.show_in_folder))
                        }
                    }
                }
            }
            if (!skipping) {
                SectionTitle(R.string.conflict_what)
                Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(4.dp)) {
                    conflict.choices().forEach { choice ->
                        OutlinedButton({ onChoose(choice) }, Modifier.fillMaxWidth(), enabled) {
                            Text(choice.words(names), textAlign = TextAlign.Center)
                        }
                    }
                }
                Note(conflict.consequence(context, names, sync))
            }
        }
        if (comparable) lineComparison(compared, rows, names, twoColumns, { opened = opened + it }) { tries += 1 }
    }
}

private val WIDEST = 960.dp
private val TWO_COLUMNS = 600.dp

/** What is in a version: how a text begins, a picture, or the symbol of its kind. */
@Composable
private fun Inside(
    ferry: Ferry,
    conflict: ConflictRecord,
    side: SyncSide,
    glance: Glance?,
) {
    val begins = glance?.begins
    if (begins != null) {
        val spoken = stringResource(R.string.conflict_begins, begins)
        Surface(shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.surfaceContainerLowest) {
            Text(
                begins,
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = PICTURE)
                    .padding(8.dp)
                    .semantics { contentDescription = spoken },
                maxLines = HEAD_LINES,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
            )
        }
        return
    }
    Box(Modifier.fillMaxWidth().heightIn(min = PICTURE), Alignment.Center) {
        val item = glance?.item
        if (item != null) return@Box FileIcon(ferry.thumbnails, item, PICTURE, large = true)
        val missing = conflict.version(side).size == null
        Symbol(
            when {
                missing && conflict.isFolder -> R.drawable.ic_folder
                missing -> R.drawable.ic_do_not_disturb_on
                else -> symbolOf(conflict.path)
            },
            Modifier.size(44.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

private val PICTURE = 84.dp
