package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
import com.roadwaffle.ferry.runtime.Ending
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.runtime.Repositories
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.ago
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RepoBranch
import java.time.LocalDate

private const val PAGE = 500u
private const val SEARCH_FROM = 12

internal suspend fun allBranches(
    core: CoreInterface,
    id: Long,
): List<RepoBranch> {
    val all = mutableListOf<RepoBranch>()
    while (true) {
        val page = core.repoBranches(id, all.size.toUInt(), PAGE)
        all += page.branches
        if (page.branches.isEmpty() || all.size >= page.total.toInt()) return all
    }
}

/** A remote branch's name without the remote's: what a branch here would be called. */
internal val RepoBranch.shortName: String get() = if (isRemote) name.substringAfter('/') else name

/** The branches here and on the remote: to switch to one, or to begin a new one. */
@Composable
fun BranchesScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.RepoChanged && it.repoId == id }) { allBranches(ferry.core, id) }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    var search by rememberSaveable { mutableStateOf("") }
    var makes by rememberSaveable { mutableStateOf(false) }
    val branches = state.value
    val busy = state.working || repositories.isBusy(id)
    Scaffold(topBar = {
        GitBar(stringResource(R.string.git_branches), onBack) {
            SymbolButton(
                R.drawable.ic_add,
                R.string.git_branch_new,
                Modifier.testTag("git-new-branch"),
            ) { makes = true }
        }
    }) { padding ->
        if (branches == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
            return@Scaffold
        }
        val found = branches.filter { it.name.contains(search.trim(), ignoreCase = true) }
        val here = found.filter { !it.isRemote }
        val names = branches.filter { !it.isRemote }.map { it.name }.toSet()
        // One that is here already is reached through its own row.
        val there = found.filter { it.isRemote && it.shortName !in names && it.shortName != "HEAD" }
        LazyColumn(Modifier.padding(padding).imePadding().testTag("branches"), contentPadding = readable()) {
            if (branches.size >= SEARCH_FROM) {
                item { GitField(R.string.git_branch_search, search) { search = it } }
            }
            if (here.isNotEmpty()) item { SectionTitle(R.string.git_on_device) }
            items(here, key = { "here-${it.name}" }) { branch ->
                BranchRow(branch, enabled = !busy) { model.act { ferry.core.repoSwitchBranch(id, branch.name) } }
            }
            if (there.isNotEmpty()) item { SectionTitle(R.string.git_on_remote) }
            items(there, key = { "there-${it.name}" }) { branch ->
                BranchRow(branch, enabled = !busy) { model.act { ferry.core.repoSwitchBranch(id, branch.name) } }
            }
        }
    }
    if (makes) {
        val current = branches?.firstOrNull { it.isCurrent }?.name
        NewBranchDialog(current, branches.orEmpty().map { it.shortName }.toSet(), { makes = false }) { name ->
            model.act { ferry.core.repoCreateBranch(id, name, null, true) }
        }
    }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun BranchRow(
    branch: RepoBranch,
    enabled: Boolean,
    onSwitch: () -> Unit,
) {
    val context = LocalContext.current
    Row(
        title = if (branch.isRemote) branch.shortName else branch.name,
        icon = if (branch.isCurrent) R.drawable.ic_check_circle_filled else R.drawable.ic_fork_right,
        detail =
            listOfNotNull(
                stringResource(R.string.git_branch_current).takeIf { branch.isCurrent },
                ago(context, branch.committedMs),
                branch.summary.ifEmpty { null },
            ).joinToString(" · "),
        tint = if (branch.isCurrent) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        onClick = if (enabled && !branch.isCurrent) onSwitch else null,
    )
}

@Composable
private fun NewBranchDialog(
    current: String?,
    taken: Set<String>,
    onDismiss: () -> Unit,
    onCreate: (String) -> Unit,
) {
    var name by rememberSaveable { mutableStateOf("") }
    val wanted = name.trim()
    val refusal = GitWords.refusal(wanted, taken)
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                onCreate(wanted)
            }, enabled = wanted.isNotEmpty() && refusal == null) { Text(stringResource(R.string.git_branch_create)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.git_branch_new)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (current != null) Text(stringResource(R.string.git_branch_from, current))
                OutlinedTextField(
                    name,
                    { name = it },
                    Modifier.fillMaxWidth().testTag("git-branch-name"),
                    label = { Text(stringResource(R.string.git_branch_name)) },
                    supportingText = refusal?.let { { Text(stringResource(it)) } },
                    isError = refusal != null,
                    keyboardOptions = plainKeys(),
                    singleLine = true,
                )
            }
        },
    )
}

/**
 * The one way out when both sides changed the same files (SPEC §11.2): the work goes to a new branch, and on
 * GitHub a pull request is offered from there. Nothing was pushed, nothing was lost.
 */
@Composable
fun ConflictExitScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onPushed: (canOpenPullRequest: Boolean) -> Unit,
) = WithRepository(ferry, id, R.string.git_exit_title, onBack) { repository, state ->
    val model =
        viewModel { LoadModel(ferry.events, { false }) { allBranches(ferry.core, id).map { it.shortName }.toSet() } }
    val load by model.state.collectAsStateWithLifecycle()
    var name by rememberSaveable { mutableStateOf("") }
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    LaunchedEffect(load.value, settings.loaded) {
        val taken = load.value ?: return@LaunchedEffect
        if (!settings.loaded) return@LaunchedEffect
        // The name this phone has in Settings, which its commits give too.
        val device = settings.text(Keys.DEVICE_NAME)?.ifBlank { null } ?: android.os.Build.MODEL
        if (name.isEmpty()) name = GitWords.exitBranch(device, LocalDate.now(), taken)
    }
    Scaffold(topBar = { GitBar(stringResource(R.string.git_exit_title), onBack) }) { padding ->
        if (!GitWords.isConflict(repository.attention)) {
            Nothing(R.string.git_exit_none, null, Modifier.padding(padding))
            return@Scaffold
        }
        val wanted = name.trim()
        val refusal = GitWords.refusal(wanted, load.value.orEmpty())
        Column(
            Modifier
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("git-exit"),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                stringResource(GitWords.conflictTitle(repository.attention)),
                Modifier.padding(horizontal = 16.dp),
                style = MaterialTheme.typography.titleMedium,
            )
            Note(stringResource(R.string.git_conflict_advice))
            state.conflictFiles[id].orEmpty().forEach { Row(it, R.drawable.ic_warning) }
            SectionTitle(R.string.git_exit_body)
            GitField(R.string.git_branch_name, name, Modifier.testTag("git-exit-name")) { name = it }
            if (refusal != null) Note(stringResource(refusal), color = MaterialTheme.colorScheme.error)
            Button(
                {
                    model.act {
                        pushToNewBranch(ferry.repositories, ferry.core, id, wanted, onPushed)
                    }
                },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("git-exit-push"),
                enabled = wanted.isNotEmpty() && refusal == null && !load.working && !state.isBusy(id),
            ) {
                if (load.working) {
                    CircularProgressIndicator(Modifier.padding(2.dp), strokeWidth = 2.dp)
                } else {
                    Text(stringResource(R.string.git_exit_push))
                }
            }
            Note(
                stringResource(
                    if (repository.githubName != null) R.string.git_exit_github else R.string.git_exit_other,
                ),
            )
        }
    }
    ProblemDialog(load.failed, model::failureSeen)
}

private suspend fun pushToNewBranch(
    repositories: Repositories,
    core: CoreInterface,
    id: Long,
    name: String,
    onPushed: (Boolean) -> Unit,
) {
    try {
        val report = repositories.follow(id, core.repoPushToNewBranch(id, name))
        repositories.say(id, Ending.Pushed(name))
        onPushed(report.canOpenPullRequest)
    } catch (error: FerryException) {
        if (error.detail().code != Repositories.IDENTITY_MISSING) throw error
        repositories.askWho { pushToNewBranch(repositories, core, id, name, onPushed) }
    } finally {
        quietly { repositories.refresh(id) }
    }
}
