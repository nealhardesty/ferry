package com.roadwaffle.ferry.ui.git

import android.content.ClipData
import android.os.PersistableBundle
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Repositories
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.connections.PasswordField
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.AccountRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.GitHubScope
import uniffi.ferry_ffi.GitHubSignIn
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.RepoSignIn

internal data class SignInState(
    val code: String? = null,
    val address: String = "",
    val working: Boolean = false,
    val problem: Problem? = null,
    val done: Boolean = false,
)

/** Signing in to GitHub with a code typed in the browser, or with a token (SPEC §11.3). */
internal class SignInModel(
    private val core: CoreInterface,
    private val repositories: Repositories,
) : ViewModel() {
    val ways = core.githubSignInInfo()
    private val mutableState = MutableStateFlow(SignInState())
    val state = mutableState.asStateFlow()
    private var run: GitHubSignIn? = null

    fun begin() =
        act {
            val begun = core.githubBeginSignIn()
            run = begun
            mutableState.update { it.copy(code = begun.userCode(), address = begun.url()) }
            begun.wait()
        }

    fun withToken(token: String) = act { core.githubSignInWithToken(token.trim()) }

    private fun act(work: suspend () -> AccountRecord) {
        if (state.value.working) return
        mutableState.update { SignInState(working = true) }
        viewModelScope.launch {
            try {
                val account = work()
                // Repositories that lost their sign-in get this one: whoever signed in again expects them to go on.
                core
                    .repos()
                    .filter { it.githubName != null && !it.hasToken && it.accountId != account.id }
                    .forEach { core.setRepoSignIn(it.id, RepoSignIn.Account(account.id)) }
                repositories.readAccount()
                repositories.reload()
                mutableState.update { SignInState(done = true) }
            } catch (error: Exception) {
                mutableState.update { SignInState(problem = if (error.isCancelled()) null else error.problem()) }
            } finally {
                run = null
            }
        }
    }

    fun stop() = run?.cancel() ?: Unit

    override fun onCleared() = stop()
}

@Composable
fun GitHubSignInScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val model = viewModel { SignInModel(ferry.core, ferry.repositories) }
    val state by model.state.collectAsStateWithLifecycle()
    var token by remember { mutableStateOf("") }
    val context = LocalContext.current
    LaunchedEffect(state.done) { if (state.done) onBack() }
    Scaffold(topBar = { GitBar(stringResource(R.string.git_github_title), onBack) }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("github"),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            state.problem?.let { ProblemRow(it) }
            val code = state.code
            if (code != null) {
                CodeCard(code, state.address, model::stop)
                return@Column
            }
            if (model.ways.codeAvailable) {
                Permissions(R.string.git_code_asks, model.ways.scopes)
                Button(
                    model::begin,
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("github-code"),
                    enabled = !state.working,
                ) { Text(stringResource(R.string.git_code_action)) }
                Note(stringResource(R.string.git_code_note))
                SectionTitle(R.string.git_token_or)
            }
            PasswordField(R.string.git_token, token) { token = it }
            OutlinedButton(
                { model.withToken(token) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("github-token"),
                enabled = token.isNotBlank() && !state.working,
            ) { Text(stringResource(R.string.git_token_action)) }
            TextButton({ context.openPage(model.ways.tokenUrl) }, Modifier.padding(horizontal = 8.dp)) {
                Text(stringResource(R.string.git_token_make))
            }
            Permissions(R.string.git_token_needs, model.ways.tokenPermissions)
            Note(stringResource(R.string.git_token_note))
        }
    }
}

@Composable
private fun Permissions(
    title: Int,
    list: List<GitHubScope>,
) {
    if (list.isEmpty()) return
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(stringResource(title), style = MaterialTheme.typography.titleSmall)
        list.forEach {
            Text(it.name, style = MaterialTheme.typography.labelLarge)
            Text(
                it.reason,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

@Composable
private fun CodeCard(
    code: String,
    address: String,
    onCancel: () -> Unit,
) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember { mutableStateOf(false) }
    var noBrowser by remember { mutableStateOf(false) }
    val copy = {
        copied = true
        val clip = ClipData.newPlainText("", code)
        // Android then does not show the code in its own notice of what was copied.
        clip.description.extras = PersistableBundle().apply { putBoolean(IS_SENSITIVE, true) }
        scope.launch { clipboard.setClipEntry(ClipEntry(clip)) }
    }
    Card(Modifier.fillMaxWidth().padding(16.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.git_code), style = MaterialTheme.typography.titleSmall)
            Text(
                code,
                Modifier.testTag("github-user-code"),
                style = MaterialTheme.typography.headlineMedium.copy(fontFamily = FontFamily.Monospace),
            )
            Button({
                copy()
                noBrowser = !context.openPage(address)
            }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.git_code_open)) }
            OutlinedButton({ copy() }, Modifier.fillMaxWidth()) {
                Text(stringResource(if (copied) R.string.git_code_copied else R.string.git_code_copy))
            }
            if (noBrowser) Text("${stringResource(R.string.git_no_browser)} $address")
        }
    }
    Row(
        Modifier.padding(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        Text(stringResource(R.string.git_code_waiting))
    }
    Note(stringResource(R.string.git_code_back))
    TextButton(onCancel, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.cancel)) }
}

/** A server's user name and token, for a repository that is not on GitHub. */
@Composable
internal fun ServerSignInDialog(
    ferry: Ferry,
    repository: RepoRecord,
    onDismiss: () -> Unit,
) {
    var user by remember { mutableStateOf(repository.userName.orEmpty()) }
    var token by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                ferry.launch {
                    ferry.repositories.trying {
                        ferry.core.setRepoSignIn(repository.id, RepoSignIn.Token(user.trim(), token.trim()))
                        ferry.repositories.refresh(repository.id)
                    }
                }
            }, enabled = token.isNotBlank()) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.form_sign_in)) },
        text = {
            Column {
                GitField(R.string.git_user, user) { user = it }
                PasswordField(R.string.git_token, token) { token = it }
                Note(stringResource(R.string.git_token_note_server))
            }
        },
    )
}

/** `ClipDescription.EXTRA_IS_SENSITIVE`, by its value: Android has the name since 13, and 12 passes over it. */
private const val IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
