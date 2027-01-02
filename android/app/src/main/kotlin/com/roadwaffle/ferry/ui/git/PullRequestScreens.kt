package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.syncs.RadioChoice
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.PullRequest
import uniffi.ferry_ffi.PullRequestCheckState
import uniffi.ferry_ffi.PullRequestComments
import uniffi.ferry_ffi.PullRequestDetail
import uniffi.ferry_ffi.PullRequestDraft
import uniffi.ferry_ffi.PullRequestFilePage
import uniffi.ferry_ffi.PullRequestFilter
import uniffi.ferry_ffi.PullRequestState
import uniffi.ferry_ffi.RepoBranch

private fun PullRequestState.words() =
    when (this) {
        PullRequestState.OPEN -> R.string.git_open_state
        PullRequestState.DRAFT -> R.string.git_draft_state
        PullRequestState.MERGED -> R.string.git_merged_state
        PullRequestState.CLOSED -> R.string.git_closed_state
    }

/** What GitHub said no to, with the way to sign in when that is what it wants. */
@Composable
private fun GitHubProblem(
    problem: Problem,
    modifier: Modifier,
    onRetry: () -> Unit,
    onGitHub: () -> Unit,
) = Column(modifier) {
    ProblemRow(problem)
    val signsIn = GitWords.isSignIn(problem.code)
    OutlinedButton(if (signsIn) onGitHub else onRetry, Modifier.padding(16.dp)) {
        Text(stringResource(if (signsIn) R.string.git_again else R.string.try_again))
    }
}

/** A repository's pull requests on GitHub (SPEC §11.4). Reviewing and merging are one tap away, there. */
@Composable
fun PullRequestsScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onOpen: (Long) -> Unit,
    onNew: () -> Unit,
    onGitHub: () -> Unit,
) {
    var open by rememberSaveable { mutableStateOf(true) }
    Scaffold(topBar = {
        GitBar(stringResource(R.string.git_requests), onBack) {
            SymbolButton(R.drawable.ic_add, R.string.git_request_new, Modifier.testTag("git-new-request"), onNew)
        }
    }) { padding ->
        Column(Modifier.padding(padding)) {
            SingleChoiceSegmentedButtonRow(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).selectableGroup(),
            ) {
                listOf(true to R.string.git_open_state, false to R.string.git_closed_state).forEachIndexed {
                    index,
                    (value, words),
                    ->
                    SegmentedButton(open == value, { open = value }, SegmentedButtonDefaults.itemShape(index, 2)) {
                        Text(stringResource(words))
                    }
                }
            }
            val model =
                viewModel(key = "requests-$open") {
                    LoadModel(ferry.events, { false }) {
                        val filter = if (open) PullRequestFilter.OPEN else PullRequestFilter.CLOSED
                        ferry.core.repoPullRequests(id, filter, 1u).pullRequests
                    }
                }
            // Coming back from one that was just opened, or from signing in, reads the list again.
            androidx.lifecycle.compose.LifecycleResumeEffect(open) {
                model.act {}
                onPauseOrDispose {}
            }
            val state by model.state.collectAsStateWithLifecycle()
            val requests = state.value
            val problem = state.problem
            when {
                problem != null -> {
                    GitHubProblem(problem, Modifier, { model.act {} }, onGitHub)
                }

                requests == null -> {
                    Waiting()
                }

                requests.isEmpty() -> {
                    Nothing(
                        R.string.git_requests_none,
                        if (open) R.string.git_requests_none_open else R.string.git_requests_none_closed,
                    )
                }

                else -> {
                    LazyColumn(Modifier.testTag("requests"), contentPadding = readable()) {
                        items(requests, key = { it.number }) { RequestRow(it) { onOpen(it.number) } }
                    }
                }
            }
        }
    }
}

@Composable
private fun RequestRow(
    request: PullRequest,
    onClick: () -> Unit,
) {
    val context = LocalContext.current
    val parts =
        listOf(
            stringResource(request.state.words()),
            "#${request.number}",
            request.author,
            ago(context, request.updatedMs),
        )
    Row(
        title = request.title,
        icon = if (request.state == PullRequestState.MERGED) R.drawable.ic_merge else R.drawable.ic_fork_right,
        detail = parts.joinToString(" · "),
        onClick = onClick,
    )
}

private class RequestPage(
    val detail: PullRequestDetail,
    val comments: PullRequestComments,
    val files: PullRequestFilePage,
)

/** One pull request, to read. */
@Composable
fun PullRequestScreen(
    ferry: Ferry,
    id: Long,
    number: Long,
    onBack: () -> Unit,
    onFile: (String) -> Unit,
    onGitHub: () -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { false }) {
                RequestPage(
                    ferry.core.repoPullRequest(id, number),
                    ferry.core.repoPullRequestComments(id, number),
                    ferry.core.repoPullRequestFiles(id, number, 1u),
                )
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val page = state.value
    Scaffold(topBar = {
        GitBar("${stringResource(R.string.git_request)} #$number", onBack) {
            page?.let {
                SymbolButton(R.drawable.ic_open_in_new, R.string.git_open_github) {
                    context.openPage(it.detail.pullRequest.webUrl)
                }
            }
        }
    }) { padding ->
        val problem = state.problem
        when {
            page != null -> RequestContent(page, Modifier.padding(padding), onFile)
            problem != null -> GitHubProblem(problem, Modifier.padding(padding), { model.act {} }, onGitHub)
            else -> Waiting(Modifier.padding(padding))
        }
    }
}

@Composable
private fun RequestContent(
    page: RequestPage,
    modifier: Modifier,
    onFile: (String) -> Unit,
) {
    val context = LocalContext.current
    val detail = page.detail
    val request = detail.pullRequest
    LazyColumn(modifier.testTag("request"), contentPadding = readable()) {
        item {
            Text(
                request.title,
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                style = MaterialTheme.typography.titleMedium,
            )
            val wants = stringResource(R.string.git_request_wants, request.author, request.head, request.base)
            Note("${stringResource(request.state.words())} · $wants")
            if (detail.body.isNotBlank()) {
                Written(detail.body, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
            OutlinedButton(
                { context.openPage(request.webUrl) },
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Text(stringResource(R.string.git_open_github))
            }
            Note(stringResource(R.string.git_request_github))
        }
        if (detail.checks.isNotEmpty() || detail.checksUnavailable) {
            item { SectionTitle(R.string.git_checks) }
            if (detail.checksUnavailable) item { Note(stringResource(R.string.git_checks_none)) }
            items(detail.checks) { check ->
                Row(
                    title = check.name,
                    icon = check.state.icon(),
                    detail = listOfNotNull(stringResource(check.state.words()), check.summary).joinToString(" · "),
                    onClick = check.webUrl?.let { page -> { context.openPage(page) } },
                )
            }
        }
        if (page.files.files.isNotEmpty()) {
            item { SectionTitle(R.string.git_files) }
            items(page.files.files, key = { "file-${it.path}" }) { file ->
                FileChangeRow(
                    FileChange(file.path, file.oldPath, file.kind, file.added.toInt(), file.removed.toInt()),
                ) {
                    onFile(file.path)
                }
            }
        }
        if (page.comments.comments.isNotEmpty()) {
            item { SectionTitle(R.string.git_comments) }
            items(page.comments.comments, key = { "comment-${it.webUrl}" }) { comment ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    val who =
                        comment.path?.let { stringResource(R.string.git_comment_on, comment.author, lastName(it)) }
                            ?: comment.author
                    Text("$who · ${ago(context, comment.createdMs)}", style = MaterialTheme.typography.labelMedium)
                    Written(comment.body)
                }
            }
        }
        if (page.files.nextPage != null || page.comments.truncated) {
            item { Note(stringResource(R.string.git_request_more)) }
        }
    }
}

private fun PullRequestCheckState.words() =
    when (this) {
        PullRequestCheckState.RUNNING -> R.string.git_check_running
        PullRequestCheckState.PASSED -> R.string.git_check_passed
        PullRequestCheckState.FAILED -> R.string.git_check_failed
        PullRequestCheckState.SKIPPED -> R.string.git_check_skipped
    }

private fun PullRequestCheckState.icon() =
    when (this) {
        PullRequestCheckState.RUNNING -> R.drawable.ic_schedule
        PullRequestCheckState.PASSED -> R.drawable.ic_check_circle
        PullRequestCheckState.FAILED -> R.drawable.ic_error
        PullRequestCheckState.SKIPPED -> R.drawable.ic_do_not_disturb_on
    }

/** What was written stays when the phone is folded or turned. */
private val draftSaver =
    listSaver<PullRequestDraft?, Any>(
        save = { draft -> draft?.let { listOf(it.title, it.body, it.head, it.base, it.draft) }.orEmpty() },
        restore = { kept ->
            if (kept.isEmpty()) {
                null
            } else {
                PullRequestDraft(
                    kept[0] as String,
                    kept[1] as String,
                    kept[2] as String,
                    kept[3] as String,
                    kept[4] as Boolean,
                )
            }
        },
    )

/** What the core fills in, and the branches it can go into. */
internal class NewRequest(
    val draft: PullRequestDraft,
    val bases: List<String>,
) {
    companion object {
        suspend fun read(
            core: CoreInterface,
            id: Long,
        ): NewRequest {
            val draft = core.repoPullRequestDraft(id)
            // Without the list the branch the core chose is still good.
            var branches = emptyList<RepoBranch>()
            quietly { branches = allBranches(core, id) }
            return NewRequest(draft, basesOf(branches, draft))
        }

        /** Only what GitHub has can be gone into: a branch that is here alone is not in the list. */
        fun basesOf(
            branches: List<RepoBranch>,
            draft: PullRequestDraft,
        ): List<String> {
            val there = branches.filter { it.isRemote }.map { it.shortName }.filter { it != "HEAD" && it != draft.head }
            return (listOf(draft.base) + there.sorted()).distinct()
        }
    }
}

/** The branch a pull request goes into: chosen, since a name that is mistyped would be found out only on sending. */
@Composable
private fun IntoBranch(
    base: String,
    bases: List<String>,
    onChoose: (String) -> Unit,
) {
    var chooses by rememberSaveable { mutableStateOf(false) }
    Row(
        stringResource(R.string.git_request_into),
        R.drawable.ic_merge,
        Modifier.testTag("git-request-into"),
        detail = base,
        onClick = if (bases.size > 1) ({ chooses = true }) else null,
    )
    if (!chooses) return
    AlertDialog(
        onDismissRequest = { chooses = false },
        confirmButton = {},
        dismissButton = { TextButton({ chooses = false }) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.git_request_into)) },
        text = {
            LazyColumn {
                items(bases, key = { it }) { name ->
                    RadioChoice(name, name == base) {
                        chooses = false
                        onChoose(name)
                    }
                }
            }
        },
    )
}

/** Opens a pull request from the branch in use. */
@Composable
fun NewPullRequestScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onOpened: (Long) -> Unit,
    onGitHub: () -> Unit,
) {
    var draft by rememberSaveable(stateSaver = draftSaver) { mutableStateOf<PullRequestDraft?>(null) }
    val model =
        viewModel {
            LoadModel(ferry.events, { false }) { NewRequest.read(ferry.core, id) }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val now = draft ?: state.value?.draft
    Scaffold(topBar = { GitBar(stringResource(R.string.git_request_new), onBack) }) { padding ->
        val problem = state.problem
        when {
            now == null && problem != null -> {
                GitHubProblem(problem, Modifier.padding(padding), { model.act {} }, onGitHub)
            }

            now == null -> {
                Waiting(Modifier.padding(padding))
            }

            else -> {
                Column(
                    Modifier
                        .padding(padding)
                        .imePadding()
                        .verticalScroll(rememberScrollState())
                        .padding(readable())
                        .testTag("new-request"),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Row(stringResource(R.string.git_request_from), R.drawable.ic_fork_right, detail = now.head)
                    IntoBranch(now.base, state.value?.bases.orEmpty()) { draft = now.copy(base = it) }
                    if (now.head ==
                        now.base
                    ) {
                        Note(stringResource(R.string.git_request_branch), color = MaterialTheme.colorScheme.error)
                    }
                    OutlinedTextField(
                        now.title,
                        { draft = now.copy(title = it) },
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("git-request-title"),
                        label = { Text(stringResource(R.string.git_request_title)) },
                    )
                    OutlinedTextField(
                        now.body,
                        { draft = now.copy(body = it) },
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                        label = { Text(stringResource(R.string.git_request_body)) },
                        minLines = 4,
                    )
                    Row(
                        stringResource(R.string.git_request_draft),
                        R.drawable.ic_edit,
                        Modifier.switched(now.draft),
                        onClick = { draft = now.copy(draft = !now.draft) },
                        trailing = { Switch(now.draft, onCheckedChange = null) },
                    )
                    Button(
                        {
                            model.act {
                                val made =
                                    ferry.core.repoOpenPullRequest(
                                        id,
                                        now.copy(title = now.title.trim(), base = now.base.trim()),
                                    )
                                onOpened(made.number)
                            }
                        },
                        Modifier.fillMaxWidth().padding(16.dp).testTag("git-request-open"),
                        enabled =
                            now.title.isNotBlank() && now.base.isNotBlank() && now.head != now.base.trim() &&
                                !state.working,
                    ) { Text(stringResource(R.string.git_request_open)) }
                }
            }
        }
    }
    val failed = state.failed
    if (failed != null && GitWords.isSignIn(failed.code)) {
        GitHubAsk(failed, model::failureSeen, onGitHub)
    } else {
        ProblemDialog(failed, model::failureSeen)
    }
}

@Composable
private fun GitHubAsk(
    problem: Problem,
    onDismiss: () -> Unit,
    onGitHub: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    confirmButton = {
        TextButton({
            onDismiss()
            onGitHub()
        }) { Text(stringResource(R.string.git_sign_in)) }
    },
    dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    title = { Text(stringResource(problem.headline)) },
    text = { Text(stringResource(problem.advice)) },
)
