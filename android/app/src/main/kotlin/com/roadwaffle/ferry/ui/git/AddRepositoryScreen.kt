package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CertificateAsk
import com.roadwaffle.ferry.runtime.Cloning
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Places
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitAddress
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.GitHubRepository
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.RepoCloneRequest
import uniffi.ferry_ffi.RepoPhase
import uniffi.ferry_ffi.RepoSignIn

/** Where a clone goes. */
internal sealed interface CloneInto {
    /** `Ferry/Repositories` on the phone, or Ferry's own folder where that may not be used. */
    data object Own : CloneInto

    data class Folder(
        val locationId: Long,
        val path: String,
    ) : CloneInto
}

internal data class AddState(
    val address: String = "",
    val user: String = "",
    val token: String = "",
    val into: CloneInto = CloneInto.Own,
    val shallow: Boolean = false,
    val query: String = "",
    val found: List<GitHubRepository> = emptyList(),
    val next: UInt? = null,
    val listed: Boolean = false,
    val listProblem: Problem? = null,
    val problem: Problem? = null,
    /** The location of the new repository, once it is there. */
    val cloned: Long? = null,
) {
    val normalized: String? = GitAddress.normalized(address)
}

/** Adding a repository (SPEC §11.1): the list on GitHub, or an address with a user name and token. */
internal class AddRepositoryModel(
    private val ferry: Ferry,
) : ViewModel() {
    private val mutableState = MutableStateFlow(AddState())
    val state = mutableState.asStateFlow()
    private var listing: Job? = null

    fun change(how: (AddState) -> AddState) = mutableState.update { how(it).copy(problem = null) }

    fun list(wait: Long = 0) {
        val account = ferry.repositories.state.value.account ?: return
        listing?.cancel()
        listing =
            viewModelScope.launch {
                delay(wait)
                val query =
                    state.value.query
                        .trim()
                        .ifEmpty { null }
                try {
                    val page = ferry.core.githubRepositories(account.id, query, 1u)
                    mutableState.update {
                        it.copy(found = page.repositories, next = page.nextPage, listed = true, listProblem = null)
                    }
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    mutableState.update {
                        it.copy(found = emptyList(), next = null, listed = true, listProblem = error.problem())
                    }
                }
            }
    }

    fun more() {
        val account = ferry.repositories.state.value.account ?: return
        val next = state.value.next ?: return
        if (listing?.isActive == true) return
        listing =
            viewModelScope.launch {
                val query =
                    state.value.query
                        .trim()
                        .ifEmpty { null }
                try {
                    val page = ferry.core.githubRepositories(account.id, query, next)
                    mutableState.update { now ->
                        now.copy(
                            found = (now.found + page.repositories).distinctBy { it.fullName },
                            next = page.nextPage,
                        )
                    }
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    // What is listed stays; searching again asks again.
                    mutableState.update { it.copy(next = null) }
                }
            }
    }

    fun clone(repository: GitHubRepository) {
        val account = ferry.repositories.state.value.account ?: return
        clone(repository.cloneUrl, RepoSignIn.Account(account.id))
    }

    fun cloneAddress() {
        val now = state.value
        val address = now.normalized ?: return
        val account = ferry.repositories.state.value.account
        val signIn =
            when {
                now.token.isNotBlank() -> RepoSignIn.Token(now.user.trim(), now.token.trim())
                account != null && GitAddress.isGitHub(address) -> RepoSignIn.Account(account.id)
                else -> RepoSignIn.None
            }
        clone(address, signIn)
    }

    private fun clone(
        address: String,
        signIn: RepoSignIn,
    ) {
        change { it }
        viewModelScope.launch {
            try {
                val (location, folder) = place(state.value.into)
                val request =
                    RepoCloneRequest(
                        url = address,
                        signIn = signIn,
                        name = GitAddress.folderName(address),
                        locationId = location,
                        parentPath = folder,
                        depth = RECENT.takeIf { state.value.shallow },
                    )
                ferry.repositories.clone(
                    request,
                    { problem -> mutableState.update { it.copy(problem = problem) } },
                ) { made ->
                    mutableState.update { it.copy(cloned = made.locationId, token = "") }
                }
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    /** Where other apps can open the files too, when Ferry may write there. */
    private suspend fun place(into: CloneInto): Pair<Long?, String> =
        when {
            into is CloneInto.Folder -> into.locationId to into.path
            ferry.places.state.value.storageAllowed -> ferry.places.phone().id to OWN
            else -> null to ""
        }

    companion object {
        const val OWN = "${Places.OWN_FOLDER}/Repositories"

        /** How many commits "Recent history only" gets. */
        private const val RECENT = 50u
    }
}

@Composable
fun AddRepositoryScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onGitHub: () -> Unit,
    onCloned: (Long) -> Unit,
) {
    val model = viewModel { AddRepositoryModel(ferry) }
    val state by model.state.collectAsStateWithLifecycle()
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val withLocalNetwork = rememberLocalNetwork()
    var chooses by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(state.cloned) { state.cloned?.let(onCloned) }
    LaunchedEffect(repositories.account?.id) { model.list() }
    if (chooses) {
        ChooseDestination(
            ferry,
            stringResource(R.string.git_keep_in),
            stringResource(R.string.git_keep_here),
            onCancel = { chooses = false },
            offers = { it.kind == LocationKind.DEVICE },
        ) { location, path ->
            chooses = false
            model.change { it.copy(into = CloneInto.Folder(location, path)) }
        }
        return
    }
    Scaffold(topBar = { GitBar(stringResource(R.string.git_repository), onBack) }) { padding ->
        val cloning = repositories.cloning
        if (cloning != null) {
            CloningNow(cloning, Modifier.padding(padding), ferry.repositories::stopCloning)
            return@Scaffold
        }
        LazyColumn(Modifier.padding(padding).imePadding().testTag("add-repository"), contentPadding = readable()) {
            item {
                state.problem?.let { ProblemRow(it) }
                SectionTitle(R.string.git_from_address)
                AddressFields(state, model::change) {
                    if (GitAddress.isLocal(state.normalized.orEmpty())) {
                        withLocalNetwork(model::cloneAddress)
                    } else {
                        model.cloneAddress()
                    }
                }
                SectionTitle(R.string.git_options)
                val into = state.into
                Row(
                    stringResource(R.string.git_keep_in),
                    R.drawable.ic_folder,
                    detail =
                        when {
                            into is CloneInto.Folder -> {
                                listOf(
                                    places.name(into.locationId),
                                    into.path,
                                ).filter { it.isNotEmpty() }.joinToString(" › ")
                            }

                            places.storageAllowed -> {
                                stringResource(R.string.git_keep_own)
                            }

                            else -> {
                                stringResource(R.string.git_keep_hidden)
                            }
                        },
                    onClick = { chooses = true },
                )
                Row(
                    stringResource(R.string.git_shallow),
                    R.drawable.ic_history,
                    Modifier.switched(state.shallow),
                    onClick = { model.change { it.copy(shallow = !it.shallow) } },
                    trailing = { Switch(state.shallow, onCheckedChange = null) },
                )
                Note(stringResource(R.string.git_shallow_note))
                SectionTitle(R.string.git_from_github)
                if (repositories.account == null) {
                    Row(stringResource(R.string.git_sign_in_github), R.drawable.ic_fork_right, onClick = onGitHub)
                } else {
                    GitField(R.string.git_search, state.query) { typed ->
                        model.change { it.copy(query = typed) }
                        model.list(TYPING_MS)
                    }
                    Note(stringResource(R.string.git_tap_to_clone))
                    state.listProblem?.let { ProblemRow(it) }
                    if (state.listed && state.found.isEmpty() && state.listProblem == null) {
                        Note(stringResource(R.string.git_none_found))
                    }
                }
            }
            if (repositories.account != null) {
                items(state.found, key = { it.fullName }) { GitHubRow(it) { model.clone(it) } }
                state.next?.let { next -> item(key = "next-$next") { LaunchedEffect(next) { model.more() } } }
            }
            item { Note(stringResource(R.string.git_existing)) }
        }
    }
}

private const val TYPING_MS = 400L

@Composable
private fun AddressFields(
    state: AddState,
    change: ((AddState) -> AddState) -> Unit,
    onClone: () -> Unit,
) {
    GitField(
        R.string.git_address,
        state.address,
        Modifier.testTag("git-address"),
        placeholder = "https://example.com/name.git",
        type = KeyboardType.Uri,
    ) { typed -> change { it.copy(address = typed) } }
    val isRefused =
        "://" in state.address && state.normalized == null && state.address.length > "https://".length + 2
    val note =
        when {
            GitAddress.isSsh(state.address) -> R.string.git_ssh_note
            isRefused -> R.string.git_https_note
            else -> null
        }
    if (note != null) Note(stringResource(note), color = MaterialTheme.colorScheme.error)
    if (state.normalized == null) return
    GitField(R.string.git_user, state.user, Modifier.testTag("git-user")) { typed -> change { it.copy(user = typed) } }
    PasswordField(R.string.git_token, state.token) { typed -> change { it.copy(token = typed) } }
    Note(stringResource(R.string.git_public_note))
    Button(onClone, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("git-clone")) {
        Text(stringResource(R.string.git_clone))
    }
}

@Composable
private fun GitHubRow(
    repository: GitHubRepository,
    onClick: () -> Unit,
) {
    val context = LocalContext.current
    Row(
        title = repository.fullName,
        icon = if (repository.isPrivate) R.drawable.ic_lock else R.drawable.ic_fork_right,
        detail =
            listOfNotNull(
                stringResource(R.string.git_private).takeIf { repository.isPrivate },
                bytes(context, repository.sizeBytes).takeIf { repository.sizeBytes > 0uL },
                repository.pushedMs?.let { ago(context, it) },
                repository.description,
            ).joinToString(" · ").ifEmpty { null },
        onClick = onClick,
    )
}

@Composable
private fun CloningNow(
    cloning: Cloning,
    modifier: Modifier,
    onStop: () -> Unit,
) = Column(
    modifier.fillMaxWidth().padding(16.dp).testTag("cloning"),
    verticalArrangement = Arrangement.spacedBy(16.dp),
) {
    val context = LocalContext.current
    val progress = cloning.progress
    Text(stringResource(R.string.git_cloning, cloning.name), style = MaterialTheme.typography.titleMedium)
    if (progress != null && progress.total > 0uL) {
        LinearProgressIndicator(
            { (progress.done.toDouble() / progress.total.toDouble()).toFloat().coerceIn(0f, 1f) },
            Modifier.fillMaxWidth(),
        )
    } else {
        LinearProgressIndicator(Modifier.fillMaxWidth())
    }
    val words =
        when (progress?.phase) {
            null, RepoPhase.WAITING -> R.string.git_phase_waiting
            RepoPhase.CONNECTING -> R.string.git_phase_connecting
            RepoPhase.WRITING_FILES -> R.string.git_phase_files
            else -> R.string.git_phase_receiving
        }
    val received = progress?.bytes?.takeIf { it > 0uL }?.let { bytes(context, it) }
    Text(
        listOfNotNull(stringResource(words), received).joinToString(" · "),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    OutlinedButton(onStop) { Text(stringResource(R.string.cancel)) }
    Note(stringResource(R.string.git_cloning_note))
}

/** A server that vouches for itself: what that means, its fingerprint, and the choice (SPEC §8.7). */
@Composable
internal fun CertificateDialog(
    ask: CertificateAsk,
    onAnswer: (Boolean) -> Unit,
) = AlertDialog(
    // Only one of the two buttons answers.
    onDismissRequest = {},
    confirmButton = {
        TextButton(
            { onAnswer(true) },
            Modifier.testTag("trust"),
        ) { Text(stringResource(R.string.git_certificate_trust)) }
    },
    dismissButton = { TextButton({ onAnswer(false) }) { Text(stringResource(R.string.git_certificate_dont)) } },
    title = { Text(stringResource(R.string.git_certificate_title)) },
    text = {
        Column(
            Modifier.verticalScrollable(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(stringResource(R.string.git_certificate_body, ask.host))
            Text(stringResource(R.string.git_certificate_fingerprint), style = MaterialTheme.typography.titleSmall)
            SelectionContainer {
                Text(
                    ask.certificate.fingerprintShown,
                    Modifier.testTag("fingerprint"),
                    style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                )
            }
        }
    },
)

@Composable
private fun Modifier.verticalScrollable() =
    this.then(Modifier.verticalScroll(androidx.compose.foundation.rememberScrollState()))
