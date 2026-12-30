package com.roadwaffle.ferry.ui.git

import android.content.ClipData
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.time
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RepoCommit
import uniffi.ferry_ffi.RepoDiffScope
import uniffi.ferry_ffi.RepoHistoryRequest

internal class History(
    private val core: CoreInterface,
    private val id: Long,
) {
    data class Page(
        val commits: List<RepoCommit>,
        val next: String?,
        val cutOff: Boolean,
    )

    /** How many were shown: read again, the list keeps its length. */
    private var wanted = PAGE

    suspend fun read(): Page {
        val commits = mutableListOf<RepoCommit>()
        var after: String? = null
        while (true) {
            val page = core.repoHistory(id, RepoHistoryRequest(null, null, after, PAGE.toUInt()))
            commits += page.commits
            after = page.next
            if (after == null || commits.size >= wanted) return Page(commits, after, page.cutOff)
        }
    }

    fun more() {
        wanted += PAGE
    }

    private companion object {
        const val PAGE = 50
    }
}

internal class HistoryHolder(
    val history: History,
) : ViewModel()

/** The commits of the current branch, newest first. */
@Composable
fun HistoryScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onCommit: (String) -> Unit,
) {
    // Kept with the model, so that folding the phone keeps the length of the list.
    val history = viewModel { HistoryHolder(History(ferry.core, id)) }.history
    val model =
        viewModel { LoadModel(ferry.events, { it is Event.RepoChanged && it.repoId == id }) { history.read() } }
    val state by model.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val page = state.value
    Scaffold(topBar = { GitBar(stringResource(R.string.git_history), onBack) }) { padding ->
        if (page == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
            return@Scaffold
        }
        LazyColumn(Modifier.padding(padding).testTag("history"), contentPadding = readable()) {
            if (page.commits.isEmpty()) item { Nothing(R.string.git_history_none, R.string.git_history_none_body) }
            items(page.commits, key = { it.id }) { commit ->
                Row(
                    title = commit.summary,
                    icon = if (commit.pushed) R.drawable.ic_check else R.drawable.ic_radio_button_unchecked,
                    detail =
                        listOfNotNull(
                            commit.authorName,
                            ago(context, commit.committedMs),
                            stringResource(R.string.git_not_pushed_yet).takeIf { !commit.pushed },
                        ).joinToString(" · "),
                    onClick = { onCommit(commit.id) },
                )
            }
            if (page.next != null) {
                item(key = "more-${page.next}") {
                    LaunchedEffect(page.next) {
                        history.more()
                        model.act {}
                    }
                    CircularProgressIndicator(Modifier.padding(16.dp))
                }
            } else if (page.cutOff) {
                item {
                    Note(stringResource(R.string.git_older_note))
                    TextButton(
                        { model.act { ferry.repositories.follow(id, ferry.core.repoDeepen(id, null)) } },
                        Modifier.padding(horizontal = 8.dp),
                        enabled = !state.working,
                    ) { Text(stringResource(R.string.git_older)) }
                }
            }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

private data class CommitDetail(
    val commit: RepoCommit?,
    val files: List<FileChange>,
)

/** One commit: who, when, why, and the files it changed. */
@Composable
fun CommitScreen(
    ferry: Ferry,
    id: Long,
    commitId: String,
    onBack: () -> Unit,
    onFile: (String) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { false }) {
                val commit =
                    ferry.core
                        .repoHistory(
                            id,
                            RepoHistoryRequest(commitId, null, null, 1u),
                        ).commits
                        .firstOrNull()
                val files = ferry.core.repoDiffFiles(id, RepoDiffScope.Commit(commitId)).files
                CommitDetail(
                    commit,
                    files.map { FileChange(it.path, it.oldPath, it.kind, it.added?.toInt(), it.removed?.toInt()) },
                )
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val detail = state.value
    Scaffold(topBar = { GitBar(stringResource(R.string.git_commit), onBack) }) { padding ->
        if (detail == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
            return@Scaffold
        }
        LazyColumn(Modifier.padding(padding).testTag("commit"), contentPadding = readable()) {
            detail.commit?.let { commit ->
                item {
                    Text(
                        commit.summary,
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        style = MaterialTheme.typography.titleMedium,
                    )
                    if (commit.body.isNotBlank()) {
                        Text(commit.body.trim(), Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    }
                    Row(
                        stringResource(R.string.git_author),
                        R.drawable.ic_info,
                        detail = "${commit.authorName}\n${commit.authorEmail}",
                    )
                    Row(
                        stringResource(R.string.git_date),
                        R.drawable.ic_schedule,
                        detail = "${date(context, commit.authoredMs)}, ${time(context, commit.authoredMs)}",
                    )
                    Row(
                        stringResource(R.string.git_id),
                        R.drawable.ic_code,
                        detail = commit.id,
                        trailing = {
                            TextButton({
                                scope.launch {
                                    clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", commit.id)))
                                }
                            }) { Text(stringResource(R.string.git_copy)) }
                        },
                    )
                }
            }
            item { SectionTitle(R.string.git_files) }
            items(detail.files, key = { it.path }) { file -> FileChangeRow(file) { onFile(file.path) } }
        }
    }
}
