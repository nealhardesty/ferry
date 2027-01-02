package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.rememberPathOpener
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Heading
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.choices
import com.roadwaffle.ferry.words.consequence
import com.roadwaffle.ferry.words.explanation
import com.roadwaffle.ferry.words.isComparableText
import com.roadwaffle.ferry.words.newer
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.words
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SyncDraft

/** What waits for an answer, and what was settled in the last 30 days. */
internal data class Conflicts(
    val open: List<ConflictRecord>,
    val resolved: List<ConflictRecord>,
) {
    companion object {
        private const val PAGE = 100u
        private const val MOST = 1000

        suspend fun read(
            core: CoreInterface,
            syncId: Long?,
        ): Conflicts {
            val all = mutableListOf<ConflictRecord>()
            var after: Long? = null
            do {
                val page = core.conflicts(syncId, openOnly = false, after = after, limit = PAGE)
                all += page.conflicts
                after = page.next
            } while (after != null && all.size < MOST)
            val (open, resolved) = all.partition { it.open }
            return Conflicts(open, resolved.sortedByDescending { it.resolvedMs ?: 0 })
        }
    }
}

/** The files a sync, or any sync, could not decide about: both versions, and one tap for each answer (SPEC §6.7). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConflictsScreen(
    ferry: Ferry,
    /** `null`: those of every sync. */
    syncId: Long?,
    onBack: () -> Unit,
    onView: (Long, String) -> Unit,
    onFolder: (Long, String) -> Unit,
    /** Opens one conflict's own screen. */
    onLook: (Long) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                Conflicts.read(ferry.core, syncId)
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val removed = stringResource(R.string.place_removed)
    val decide = rememberDecide(ferry, model, syncs)
    val open = rememberPathOpener(ferry, onView, onFolder)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.conflicts_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val conflicts = state.value
        if (conflicts == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (conflicts.open.isEmpty() && conflicts.resolved.isEmpty()) {
            EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.conflicts_none),
                stringResource(R.string.conflicts_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("conflicts"), contentPadding = readable()) {
                if (conflicts.open.isEmpty()) {
                    item { Row(stringResource(R.string.conflicts_none), R.drawable.ic_check) }
                }
                conflicts.open.groupBy { it.syncId }.forEach { (id, ofSync) ->
                    val settings = syncs.settings(id)
                    if (syncId == null && settings != null) item(key = "sync-$id") { Heading(settings.name) }
                    items(ofSync, key = { it.id }) { conflict ->
                        val skipping = syncs.isSkipping(conflict)
                        ConflictCard(
                            conflict,
                            places.names(conflict, removed),
                            settings,
                            skipping,
                            enabled = !state.working,
                            onOpen = { open(it, conflict.path) },
                            onLook = { onLook(conflict.id) },
                        ) { decide(conflict, it) }
                    }
                }
                if (conflicts.open.isNotEmpty()) item { HelpLink(HelpTopic.CONFLICTS) }
                if (conflicts.resolved.isEmpty()) return@LazyColumn
                item { SectionTitle(R.string.conflicts_resolved) }
                items(conflicts.resolved, key = { it.id }) { Resolved(it, places.names(it, removed)) }
                item { Note(stringResource(R.string.conflicts_resolved_note)) }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun ConflictCard(
    conflict: ConflictRecord,
    names: SideNames,
    sync: SyncDraft?,
    skipping: Boolean,
    enabled: Boolean,
    onOpen: (Long) -> Unit,
    onLook: () -> Unit,
    onChoose: (ConflictChoice) -> Unit,
) = Column(Modifier.padding(vertical = 8.dp)) {
    val context = LocalContext.current
    ConflictHead(conflict, names)
    if (skipping) SkippingNote()
    TwoVersions { side, modifier ->
        val version = conflict.version(side)
        val place = names.of(side)
        VersionTile(conflict, side, place, conflict.newer() == side, modifier) {
            if ((version.size ?: 0u) > 0u) OpenVersion(place) { onOpen(conflict.location(side)) }
        }
    }
    Row(
        title =
            stringResource(
                if (conflict.isComparableText()) R.string.conflict_compare else R.string.conflict_look,
            ),
        icon = R.drawable.ic_compare_arrows,
        onClick = onLook,
    )
    if (!skipping) {
        conflict.choices().forEach { choice ->
            TextButton({ onChoose(choice) }, Modifier.padding(horizontal = 8.dp), enabled) { Text(choice.words(names)) }
        }
        Note(conflict.consequence(context, names, sync))
    }
    HorizontalDivider()
}

/** Which file it is, and why Ferry asks. */
@Composable
internal fun ConflictHead(
    conflict: ConflictRecord,
    names: SideNames,
) = Row(
    title = conflict.path,
    icon = R.drawable.ic_warning,
    tint = MaterialTheme.colorScheme.tertiary,
    detail = stringResource(conflict.kind.title()) + "\n" + conflict.kind.explanation(LocalContext.current, names),
    lines = 4,
)

@Composable
internal fun SkippingNote() {
    Note(stringResource(R.string.conflict_skipping), color = MaterialTheme.colorScheme.onSurface)
    Note(stringResource(R.string.conflict_skipping_why))
}

/** The words of a text button under the facts above it, not further in by the button's own edge. */
internal fun Modifier.inLine(): Modifier = offset(x = (-12).dp)

@Composable
internal fun OpenVersion(
    place: String,
    onClick: () -> Unit,
) {
    val spoken = stringResource(R.string.conflict_open, place)
    TextButton(
        onClick,
        Modifier.inLine().semantics { contentDescription = spoken },
    ) { Text(stringResource(R.string.open)) }
}

@Composable
private fun Resolved(
    conflict: ConflictRecord,
    names: SideNames,
) {
    val context = LocalContext.current
    val how = conflict.resolution.words(context, names)
    Row(
        title = conflict.path,
        icon = R.drawable.ic_check,
        detail =
            listOfNotNull(
                conflict.resolvedMs?.let { stringResource(R.string.home_state, how, ago(context, it)) } ?: how,
                conflict.keptCopy?.let { stringResource(R.string.conflict_copy, it) },
            ).joinToString("\n"),
    )
}
