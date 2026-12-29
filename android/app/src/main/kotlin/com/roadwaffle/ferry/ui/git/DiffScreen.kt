package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.CompareStatus
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DiffLine
import uniffi.ferry_ffi.DiffLineKind
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RepoDiffHunk
import uniffi.ferry_ffi.RepoDiffScope
import uniffi.ferry_ffi.RepoDiscardPreview

/** Whose change is shown. */
@androidx.annotation.Keep
@kotlinx.serialization.Serializable
enum class DiffOf { UNSTAGED, STAGED, COMMIT, REQUEST }

internal data class Diff(
    val status: CompareStatus,
    val hunks: List<RepoDiffHunk> = emptyList(),
    val cut: Boolean = false,
) {
    companion object {
        private const val AROUND = 3u

        suspend fun read(
            core: CoreInterface,
            id: Long,
            of: DiffOf,
            ref: String,
            path: String,
        ): Diff {
            if (of == DiffOf.REQUEST) return ofRequest(core, id, ref.toLong(), path)
            val scope =
                when (of) {
                    DiffOf.STAGED -> RepoDiffScope.Staged
                    DiffOf.COMMIT -> RepoDiffScope.Commit(ref)
                    else -> RepoDiffScope.Unstaged
                }
            val diff = core.repoFileDiff(id, scope, path, AROUND)
            return Diff(diff.status, diff.hunks, diff.truncated)
        }

        private suspend fun ofRequest(
            core: CoreInterface,
            id: Long,
            number: Long,
            path: String,
        ): Diff {
            var page: UInt? = 1u
            while (page != null) {
                val files = core.repoPullRequestFiles(id, number, page)
                files.files.firstOrNull { it.path == path }?.let {
                    return Diff(if (it.withoutText) CompareStatus.NOT_TEXT else CompareStatus.DIFFERENT, it.hunks)
                }
                page = files.nextPage
            }
            return Diff(CompareStatus.SAME)
        }
    }
}

/** One file's change, line by line. */
@Composable
fun DiffScreen(
    ferry: Ferry,
    id: Long,
    of: DiffOf,
    ref: String,
    path: String,
    onBack: () -> Unit,
) {
    val local = of == DiffOf.UNSTAGED || of == DiffOf.STAGED
    val model =
        viewModel {
            LoadModel(ferry.events, { local && it is Event.RepoChanged && it.repoId == id }) {
                Diff.read(ferry.core, id, of, ref, path)
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    var asks by remember { mutableStateOf<RepoDiscardPreview?>(null) }
    val diff = state.value
    Scaffold(
        topBar = {
            GitBar(lastName(path), onBack) {
                if (of == DiffOf.UNSTAGED) {
                    TextButton(
                        { model.act { asks = ferry.core.repoDiscardPreview(id, listOf(path)) } },
                        enabled = !state.working,
                    ) { Text(stringResource(R.string.git_discard)) }
                }
                if (local) {
                    TextButton({
                        model.act {
                            if (of == DiffOf.STAGED) {
                                ferry.core.repoUnstage(id, listOf(path))
                            } else {
                                ferry.core.repoStage(id, listOf(path))
                            }
                            onBack()
                        }
                    }, enabled = !state.working) {
                        Text(stringResource(if (of == DiffOf.STAGED) R.string.git_unstage else R.string.git_stage))
                    }
                }
            }
        },
    ) { padding ->
        val modifier = Modifier.padding(padding)
        when {
            diff == null -> {
                state.problem?.let { ProblemRow(it, modifier) } ?: Waiting(modifier)
            }

            diff.status == CompareStatus.NOT_TEXT -> {
                Nothing(
                    R.string.git_diff_binary,
                    R.string.git_diff_binary_body,
                    modifier,
                )
            }

            diff.status == CompareStatus.TOO_LARGE -> {
                Nothing(
                    R.string.git_diff_large,
                    R.string.git_diff_large_body,
                    modifier,
                )
            }

            diff.hunks.isEmpty() -> {
                Nothing(R.string.git_diff_none, R.string.git_diff_none_body, modifier)
            }

            else -> {
                Lines(diff, path, modifier)
            }
        }
    }
    asks?.let { preview ->
        DiscardOneDialog(path, preview, { asks = null }) {
            model.act {
                ferry.core.repoDiscard(id, listOf(path))
                onBack()
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun Lines(
    diff: Diff,
    path: String,
    modifier: Modifier,
) {
    val rows = remember(diff) { diff.hunks.flatMap { hunk -> listOf<Any>(hunk) + hunk.lines } }
    LazyColumn(modifier.testTag("diff")) {
        item { Note(path) }
        itemsIndexed(rows) { _, row ->
            when (row) {
                is RepoDiffHunk -> HunkTitle(row)
                is DiffLine -> Line(row)
            }
        }
        if (diff.cut) item { Note(stringResource(R.string.git_diff_cut)) }
    }
}

@Composable
private fun HunkTitle(hunk: RepoDiffHunk) =
    Text(
        listOfNotNull(
            stringResource(
                R.string.git_line,
                maxOf(
                    hunk.rightStart,
                    hunk.leftStart.takeIf { hunk.rightCount == 0u } ?: 0u,
                ).toInt(),
            ),
            hunk.heading?.trim()?.ifEmpty { null },
        ).joinToString(" · "),
        Modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .padding(horizontal = 16.dp, vertical = 6.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium,
    )

/** The sign says what the tint does, for whoever cannot tell the tints apart. */
@Composable
private fun Line(line: DiffLine) {
    val added = line.kind == DiffLineKind.ADDED
    val removed = line.kind == DiffLineKind.REMOVED
    val tint =
        when {
            added -> Color(0xFF2E7D32).copy(alpha = TINT)
            removed -> MaterialTheme.colorScheme.error.copy(alpha = TINT)
            else -> Color.Transparent
        }
    val spoken =
        when {
            added -> "${stringResource(R.string.git_line_added)}: ${line.text}"
            removed -> "${stringResource(R.string.git_line_removed)}: ${line.text}"
            else -> line.text
        }
    val style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace)
    Row(
        Modifier
            .fillMaxWidth()
            .background(tint)
            .padding(end = 8.dp)
            .semantics(mergeDescendants = true) { contentDescription = spoken },
    ) {
        Text(
            (line.rightLine ?: line.leftLine)?.toString().orEmpty(),
            Modifier.width(44.dp).padding(end = 6.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.End,
            style = style,
        )
        Text(
            when {
                added -> "+"
                removed -> "\u2212"
                else -> " "
            },
            Modifier.width(14.dp),
            style = style,
        )
        Text(line.text.trimEnd('\n', '\r'), Modifier.weight(1f), style = style)
    }
}

private const val TINT = 0.18f
