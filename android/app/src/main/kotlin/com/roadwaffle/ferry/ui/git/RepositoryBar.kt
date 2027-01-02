package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.words.GitAddress
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.GitWords.unusual
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.Definition
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.RepoFolderMarks
import uniffi.ferry_ffi.RepoMark
import uniffi.ferry_ffi.RepoRecord
import java.io.File

/** What git has to say about a folder: `null` marks when it is in no repository Ferry knows. */
data class GitHere(
    val marks: RepoFolderMarks?,
    /** It holds a repository that Ferry does not have: cloned by another app, or removed before. */
    val isUnknownRepository: Boolean,
) {
    private val byName = marks?.marks.orEmpty().associate { it.name to it.mark }

    fun mark(name: String): RepoMark? = byName[name]
}

@Composable
fun rememberGitHere(
    ferry: Ferry,
    locationId: Long,
    path: String,
): LoadModel<GitHere> =
    viewModel(key = "git-here") {
        LoadModel(ferry.events, { event ->
            when (event) {
                is Event.RepoChanged -> true
                is Event.DefinitionsChanged -> event.what == Definition.REPOSITORIES
                is Event.FolderChanged -> event.locationId == locationId
                else -> false
            }
        }) {
            val marks = ferry.core.repoMarks(locationId, path)
            val place = if (marks == null) ferry.core.locations().firstOrNull { it.id == locationId } else null
            val unknown =
                place?.kind == LocationKind.DEVICE &&
                    !ferry.places.state.value
                        .isOnCard(locationId) &&
                    withContext(Dispatchers.IO) { File(File(place.path, path), ".git").isDirectory }
            GitHere(marks, unknown)
        }
    }

/** Under the path of every folder in a repository (SPEC §11.1): the branch, how things stand, and the one button. */
@Composable
fun RepositoryBar(
    ferry: Ferry,
    here: GitHere?,
    locationId: Long,
    path: String,
    onOpen: (Long) -> Unit,
) {
    val state by ferry.repositories.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var adding by remember { mutableStateOf(false) }
    val repository = here?.marks?.let { state.repository(it.repoId) }
    if (repository != null) {
        val attention = repository.attention != null || state.statuses[repository.id]?.situation?.unusual() != null
        BarRow {
            Row(
                Modifier
                    .weight(1f)
                    .clickable { onOpen(repository.id) }
                    .padding(start = 16.dp, top = 6.dp, bottom = 6.dp)
                    .testTag("git-bar"),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Symbol(
                    if (attention) R.drawable.ic_warning else R.drawable.ic_fork_right,
                    tint = if (attention) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                )
                Column(Modifier.weight(1f)) {
                    Text(
                        state.statuses[repository.id]?.branch ?: repository.branch,
                        maxLines = 1,
                        overflow = TextOverflow.MiddleEllipsis,
                        style = MaterialTheme.typography.titleSmall,
                    )
                    Text(
                        state.endings[repository.id]?.let { GitWords.ending(context, it) }
                            ?: GitWords.standing(context, repository, state),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                Symbol(R.drawable.ic_chevron_right, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            SyncButton(ferry, repository, Modifier.padding(start = 4.dp, end = 16.dp))
        }
    } else if (here?.isUnknownRepository == true && here.marks == null) {
        BarRow {
            Symbol(
                R.drawable.ic_fork_right,
                Modifier.padding(start = 16.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                stringResource(R.string.git_here),
                Modifier.weight(1f).padding(horizontal = 12.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
            FilledTonalButton(
                onClick = {
                    adding = true
                    scope.launch {
                        try {
                            ferry.repositories.add(locationId, path)
                        } catch (error: Exception) {
                            if (!error.isCancelled()) ferry.repositories.tell(error.problem())
                        } finally {
                            adding = false
                        }
                    }
                },
                modifier = Modifier.padding(end = 16.dp).testTag("git-add-here"),
                enabled = !adding,
            ) { Text(stringResource(R.string.add)) }
        }
    }
}

@Composable
private fun BarRow(content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) =
    Column {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp),
            verticalAlignment = Alignment.CenterVertically,
            content = content,
        )
        HorizontalDivider()
    }

/** Sync, or Stop while it is at work. */
@Composable
fun SyncButton(
    ferry: Ferry,
    repository: RepoRecord,
    modifier: Modifier = Modifier,
    /** The button of a whole screen, not of a row. */
    main: Boolean = false,
) {
    val state by ferry.repositories.state.collectAsStateWithLifecycle()
    val withLocalNetwork = rememberLocalNetwork()
    val syncs = repository.id in state.syncing
    val busy = state.isBusy(repository.id)
    val blocked = state.statuses[repository.id]?.situation?.unusual() != null
    val press: () -> Unit = {
        when {
            syncs -> {
                ferry.repositories.stop(repository.id)
            }

            GitAddress.isLocal(repository.remoteUrl.orEmpty()) -> {
                withLocalNetwork { ferry.repositories.sync(repository.id) }
            }

            else -> {
                ferry.repositories.sync(repository.id)
            }
        }
    }
    // One that runs by itself is not this button's to stop.
    val enabled = syncs || (!busy && !blocked)
    val content: @Composable () -> Unit = {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (busy) {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            } else {
                Symbol(R.drawable.ic_sync, Modifier.size(18.dp))
            }
            Text(
                stringResource(
                    when {
                        syncs -> R.string.stop
                        busy -> R.string.git_syncing
                        else -> R.string.git_sync
                    },
                ),
            )
        }
    }
    val tagged = modifier.testTag("git-sync")
    if (main && !syncs) {
        Button(press, tagged, enabled) { content() }
    } else {
        FilledTonalButton(press, tagged, enabled) { content() }
    }
}

/** What a repository has to say wherever the person is: a failure, and the question who commits are made as. */
@Composable
fun RepositoryDialogs(ferry: Ferry) {
    val state by ferry.repositories.state.collectAsStateWithLifecycle()
    ProblemDialog(state.problem, ferry.repositories::problemSeen)
    state.certificateAsk?.let { ask -> CertificateDialog(ask) { ferry.repositories.answer(ask, it) } }
    state.identityAsk?.let { ask ->
        var name by rememberSaveable { mutableStateOf("") }
        var email by rememberSaveable { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = ferry.repositories::identityUnanswered,
            confirmButton = {
                TextButton(
                    { ferry.repositories.answer(ask, name, email) },
                    enabled = name.isNotBlank() && email.isNotBlank(),
                ) { Text(stringResource(R.string.go_on)) }
            },
            dismissButton = {
                TextButton(ferry.repositories::identityUnanswered) { Text(stringResource(R.string.cancel)) }
            },
            title = { Text(stringResource(R.string.git_identity_title)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.git_identity_body))
                    OutlinedTextField(
                        name,
                        { name = it },
                        Modifier.fillMaxWidth().testTag("git-name"),
                        label = { Text(stringResource(R.string.form_name)) },
                        singleLine = true,
                    )
                    OutlinedTextField(
                        email,
                        { email = it },
                        Modifier.fillMaxWidth().testTag("git-email"),
                        label = { Text(stringResource(R.string.git_email)) },
                        keyboardOptions = plainKeys(KeyboardType.Email),
                        singleLine = true,
                    )
                }
            },
        )
    }
}
