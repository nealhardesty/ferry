package com.roadwaffle.ferry.ui.git

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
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
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.RepositoriesState
import com.roadwaffle.ferry.runtime.RepositoryPage
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.GitWords.unusual
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.RepoGivenBack
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.RepoSituation

/** Opens a page in the browser; `false` when the phone has none. */
internal fun Context.openPage(address: String): Boolean =
    try {
        startActivity(Intent(Intent.ACTION_VIEW, address.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

/** The repository a screen is about, or what to show instead of the screen. */
@Composable
internal fun WithRepository(
    ferry: Ferry,
    id: Long,
    title: Int,
    onBack: () -> Unit,
    content: @Composable (RepoRecord, RepositoriesState) -> Unit,
) {
    val state by ferry.repositories.state.collectAsStateWithLifecycle()
    val repository = state.repository(id)
    if (repository != null) return content(repository, state)
    Scaffold(topBar = { GitBar(stringResource(title), onBack) }) { padding ->
        if (state.loaded) {
            EmptyState(R.drawable.ic_fork_right, stringResource(R.string.git_gone), null, Modifier.padding(padding))
        } else {
            Waiting(Modifier.padding(padding))
        }
    }
}

/** One repository: how it stands, the one Sync button, and the way to everything else (SPEC §11.2). */
@Composable
fun RepositoryScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onPage: (RepositoryPage) -> Unit,
    onFolder: (Long) -> Unit,
    onGitHub: () -> Unit,
) = WithRepository(ferry, id, R.string.git_repository, onBack) { repository, state ->
    val context = LocalContext.current
    val status = state.statuses[id]
    LaunchedEffect(id) { ferry.repositories.refresh(id) }
    Scaffold(topBar = { GitBar(repository.name, onBack) }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("repository"),
        ) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    state.endings[id]?.let { GitWords.ending(context, it) }
                        ?: GitWords.standing(context, repository, state),
                    Modifier.testTag("git-standing"),
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    repository.lastSyncMs?.let { stringResource(R.string.git_last_synced, ago(context, it)) }
                        ?: stringResource(R.string.git_never_synced),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
                SyncButton(ferry, repository, Modifier.fillMaxWidth(), main = true)
            }
            Attention(ferry, repository, state, onPage, onGitHub)
            status?.givenBack?.takeIf { it.isNotEmpty() }?.let { files ->
                GivenBackCard(files, { onPage(RepositoryPage.CHANGES) }) { ferry.repositories.givenBackSeen(id, files) }
            }
            Row(
                stringResource(R.string.git_changes_title),
                R.drawable.ic_edit,
                Modifier.testTag("git-changes"),
                detail =
                    status
                        ?.changed
                        ?.toInt()
                        ?.takeIf { it > 0 }
                        ?.toString(),
                onClick = { onPage(RepositoryPage.CHANGES) },
            )
            Row(
                stringResource(R.string.git_history),
                R.drawable.ic_history,
                onClick = { onPage(RepositoryPage.HISTORY) },
            )
            Row(
                stringResource(R.string.git_branches),
                R.drawable.ic_fork_right,
                detail = status?.branch,
                onClick = { onPage(RepositoryPage.BRANCHES) },
            )
            if (repository.githubName != null) {
                Row(
                    stringResource(R.string.git_requests),
                    R.drawable.ic_merge,
                    onClick = { onPage(RepositoryPage.REQUESTS) },
                )
            }
            Row(
                stringResource(R.string.git_open_files),
                R.drawable.ic_folder,
                onClick = { onFolder(repository.locationId) },
            )
            Row(
                stringResource(R.string.git_settings),
                R.drawable.ic_settings,
                Modifier.testTag("git-settings"),
                onClick = { onPage(RepositoryPage.SETTINGS) },
            )
            repository.webUrl?.takeIf { repository.githubName != null }?.let { page ->
                Row(
                    stringResource(R.string.git_open_github),
                    R.drawable.ic_open_in_new,
                    onClick = { context.openPage(page) },
                )
            }
            HelpLink(HelpTopic.GIT)
        }
    }
}

/** What stands in the way, what it means for the person's work, and the one thing to do about it. */
@Composable
private fun Attention(
    ferry: Ferry,
    repository: RepoRecord,
    state: RepositoriesState,
    onPage: (RepositoryPage) -> Unit,
    onGitHub: () -> Unit,
) {
    val situation = state.statuses[repository.id]?.situation
    val code = repository.attention
    val unusual = situation?.unusual()
    var signsIn by remember { mutableStateOf(false) }
    when {
        unusual != null -> {
            val detached = situation == RepoSituation.DETACHED
            AttentionCard(
                stringResource(unusual),
                stringResource(if (detached) R.string.git_detached_advice else R.string.git_unusual_advice),
                stringResource(R.string.git_choose_branch).takeIf { detached },
            ) { onPage(RepositoryPage.BRANCHES) }
        }

        code == null -> {}

        GitWords.isConflict(code) -> {
            AttentionCard(
                stringResource(GitWords.conflictTitle(code)),
                stringResource(R.string.git_conflict_advice),
                stringResource(R.string.git_what_to_do),
            ) { onPage(RepositoryPage.CONFLICT) }
        }

        GitWords.isSignIn(code) -> {
            AttentionCard(
                stringResource(R.string.git_signin_title),
                stringResource(R.string.git_signin_advice),
                stringResource(R.string.git_sign_in),
            ) { if (repository.githubName != null) onGitHub() else signsIn = true }
        }

        else -> {
            val problem = failure(code)
            val known = code.startsWith("git.") || code.startsWith("github.") || code.startsWith("store.")
            AttentionCard(
                stringResource(if (known) problem.headline else R.string.git_failed_title),
                stringResource(if (known) problem.advice else R.string.git_failed_advice),
                null,
            ) {}
        }
    }
    if (signsIn) ServerSignInDialog(ferry, repository) { signsIn = false }
}

/** Another app saved these while Ferry was changing the folder. Quiet, and there until it is dismissed. */
@Composable
private fun GivenBackCard(
    files: List<RepoGivenBack>,
    onChanges: () -> Unit,
    onSeen: () -> Unit,
) {
    var listed by rememberSaveable { mutableStateOf(false) }
    val one = files.singleOrNull()
    OutlinedCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("git-given-back")) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                if (one != null && one.path.isEmpty()) {
                    stringResource(R.string.git_given_back_nameless, one.nowAt)
                } else {
                    pluralStringResource(R.plurals.git_given_back, files.size, files.size, lastName(files.first().path))
                },
                style = MaterialTheme.typography.bodyMedium,
            )
            if (one != null && one.path.isNotEmpty() && one.nowAt != one.path) {
                Text(
                    stringResource(R.string.git_given_back_beside, lastName(one.nowAt)),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (listed) files.forEach { GivenBackFile(it) }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onSeen) { Text(stringResource(R.string.ok)) }
                TextButton(onChanges) { Text(stringResource(R.string.git_given_back_changes)) }
                if (one == null) {
                    TextButton({ listed = !listed }) {
                        Text(stringResource(if (listed) R.string.git_given_back_hide else R.string.git_given_back_show))
                    }
                }
            }
        }
    }
}

@Composable
private fun GivenBackFile(file: RepoGivenBack) =
    Column {
        Text(file.path.ifEmpty { file.nowAt }, style = MaterialTheme.typography.bodyMedium)
        if (file.path.isNotEmpty() && file.nowAt != file.path) {
            Text(
                stringResource(R.string.git_given_back_now, lastName(file.nowAt)),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }

@Composable
private fun AttentionCard(
    title: String,
    advice: String,
    action: String?,
    onAction: () -> Unit,
) = Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("git-attention")) {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title, style = MaterialTheme.typography.titleSmall)
        Text(advice, style = MaterialTheme.typography.bodyMedium)
        if (action != null) FilledTonalButton(onAction) { Text(action) }
    }
}
