package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Repositories
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.rememberUnattended
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.syncs.RadioChoice
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitWords
import uniffi.ferry_ffi.AccountState
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.RepoRecord
import uniffi.ferry_ffi.RepoSettings

/** Settings › Git and GitHub: the sign-in, and who commits are made as. */
@Composable
fun GitSettingsScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onGitHub: () -> Unit,
) {
    val state by ferry.repositories.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var asks by remember { mutableStateOf(false) }
    val account = state.account
    Scaffold(topBar = { GitBar(stringResource(R.string.git_section), onBack) }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("git-settings"),
        ) {
            SectionTitle(R.string.git_github)
            if (account == null) {
                Row(
                    stringResource(R.string.git_sign_in_github),
                    R.drawable.ic_fork_right,
                    detail = stringResource(R.string.git_signed_out),
                    onClick = onGitHub,
                )
            } else {
                Row(
                    stringResource(R.string.git_signed_in_as),
                    R.drawable.ic_check_circle,
                    detail = account.login ?: account.displayName,
                )
                val refused = account.state == AccountState.NEEDS_SIGN_IN
                Row(
                    stringResource(R.string.git_again),
                    R.drawable.ic_refresh,
                    detail = if (refused) stringResource(R.string.git_signin_title) else null,
                    detailColor = MaterialTheme.colorScheme.error,
                    onClick = onGitHub,
                )
                Row(
                    stringResource(R.string.git_access),
                    R.drawable.ic_open_in_new,
                    onClick = { context.openPage(ferry.core.githubSignInInfo().revokeUrl) },
                )
                Row(stringResource(R.string.git_sign_out), R.drawable.ic_close, onClick = { asks = true })
            }
            SectionTitle(R.string.git_your_commits)
            SettingField(ferry, Repositories.AUTHOR_NAME, R.string.form_name, usual = account?.displayName)
            SettingField(ferry, Repositories.AUTHOR_EMAIL, R.string.git_email, account?.commitEmail, KeyboardType.Email)
            Note(stringResource(R.string.git_your_commits_note))
            SettingField(ferry, Repositories.COMMIT_MESSAGE, R.string.git_message_setting)
            Note(stringResource(R.string.git_message_note))
            HelpLink(HelpTopic.GIT)
        }
    }
    if (asks && account != null) {
        ConfirmDialog(
            title = stringResource(R.string.git_sign_out_title),
            body = stringResource(R.string.git_sign_out_body),
            confirm = stringResource(R.string.git_sign_out),
            destructive = true,
            onDismiss = { asks = false },
        ) { ferry.launch { ferry.repositories.trying { ferry.core.removeAccount(account.id) } } }
    }
}

/** A text the core keeps; written when the screen is left, so that no half of a word is a setting. */
@Composable
private fun SettingField(
    ferry: Ferry,
    key: String,
    label: Int,
    /** What is used while it is empty. */
    usual: String? = null,
    type: KeyboardType = KeyboardType.Text,
) {
    var read by rememberSaveable { mutableStateOf<String?>(null) }
    var text by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(key) {
        // Read already: the phone was folded or turned meanwhile, and what was typed stays.
        if (read != null) return@LaunchedEffect
        quietly {
            val now = ferry.core.settingText(key).orEmpty()
            text = now
            read = now
        }
    }
    val leaving by rememberUpdatedState({
        val before = read
        if (before != null && before != text) {
            ferry.launch { ferry.repositories.trying { Repositories.setText(ferry.core, key, text) } }
        }
    })
    DisposableEffect(key) { onDispose { leaving() } }
    GitField(label, text, Modifier.testTag(key), type = type, usual = usual) { if (read != null) text = it }
}

/** The settings of one repository. */
@Composable
fun RepositorySettingsScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onRemoved: () -> Unit,
    onGitHub: () -> Unit,
) = WithRepository(ferry, id, R.string.git_settings, onBack) { repository, _ ->
    var name by rememberSaveable { mutableStateOf(repository.authorName.orEmpty()) }
    var email by rememberSaveable { mutableStateOf(repository.authorEmail.orEmpty()) }
    var usual by remember { mutableStateOf<Pair<String?, String?>>(null to null) }
    var removes by remember { mutableStateOf(false) }
    var signsIn by remember { mutableStateOf(false) }
    LaunchedEffect(id) { quietly { ferry.core.repoIdentity(id).let { usual = it.name to it.email } } }
    val leaving by rememberUpdatedState({
        if (name.trim() != repository.authorName.orEmpty() || email.trim() != repository.authorEmail.orEmpty()) {
            change(ferry, id) {
                it.copy(authorName = name.trim().ifEmpty { null }, authorEmail = email.trim().ifEmpty { null })
            }
        }
    })
    DisposableEffect(id) { onDispose { leaving() } }
    Scaffold(topBar = { GitBar(stringResource(R.string.git_settings), onBack) }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("repository-settings"),
        ) {
            AutoSync(ferry, repository)
            SectionTitle(R.string.git_commits_here)
            GitField(R.string.form_name, name, usual = usual.first) { name = it }
            GitField(R.string.git_email, email, type = KeyboardType.Email, usual = usual.second) { email = it }
            Note(stringResource(R.string.git_commits_here_note))
            SectionTitle(R.string.form_server)
            Row(
                stringResource(R.string.git_address),
                R.drawable.ic_cloud,
                detail = repository.remoteUrl ?: stringResource(R.string.git_only_here),
            )
            if (repository.remoteUrl != null) {
                Row(
                    stringResource(R.string.git_sign_in),
                    R.drawable.ic_lock,
                    onClick = { if (repository.githubName != null) onGitHub() else signsIn = true },
                )
            }
            Row(
                stringResource(R.string.git_remove),
                R.drawable.ic_delete,
                Modifier.testTag("git-remove"),
                tint = MaterialTheme.colorScheme.error,
                onClick = { removes = true },
            )
        }
    }
    if (signsIn) ServerSignInDialog(ferry, repository) { signsIn = false }
    if (removes) {
        ConfirmDialog(
            title = stringResource(R.string.git_remove_title, repository.name),
            body = stringResource(R.string.git_remove_body),
            confirm = stringResource(R.string.remove),
            destructive = true,
            onDismiss = { removes = false },
        ) {
            ferry.launch {
                ferry.repositories.trying {
                    ferry.core.removeRepo(id)
                    ferry.repositories.reload()
                }
            }
            onRemoved()
        }
    }
}

private fun change(
    ferry: Ferry,
    id: Long,
    change: (RepoSettings) -> RepoSettings,
) = ferry.launch {
    ferry.repositories.trying {
        val now = ferry.core.repo(id)
        val settings = RepoSettings(now.name, now.autoSync, now.authorName, now.authorEmail, now.commitMessage)
        ferry.core.updateRepo(id, change(settings))
        ferry.repositories.refresh(id)
    }
}

private const val QUIET_S = 30u
private const val MORNING: UByte = 8u
private val automatic =
    listOf(
        RepoAutoSync.OnChange(QUIET_S),
        RepoAutoSync.Every(15u),
        RepoAutoSync.Every(60u),
        RepoAutoSync.Daily(MORNING, 0u),
    )

@Composable
private fun AutoSync(
    ferry: Ferry,
    repository: RepoRecord,
) {
    val context = LocalContext.current
    val unattended = rememberUnattended()
    var chooses by remember { mutableStateOf(false) }
    val set = { setting: RepoAutoSync ->
        change(ferry, repository.id) { it.copy(autoSync = setting) }
        if (setting != RepoAutoSync.Off) unattended()
    }
    val on = repository.autoSync != RepoAutoSync.Off
    Row(
        stringResource(R.string.git_auto),
        R.drawable.ic_sync,
        Modifier.testTag("git-auto").switched(on),
        onClick = { set(if (on) RepoAutoSync.Off else automatic.first()) },
        trailing = { Switch(on, onCheckedChange = null) },
    )
    if (on) {
        Row(
            stringResource(R.string.when_title),
            R.drawable.ic_schedule,
            Modifier.testTag("git-when"),
            detail = GitWords.autoSync(context, repository.autoSync),
            onClick = { chooses = true },
        )
    }
    Note(stringResource(R.string.git_auto_note))
    if (chooses) {
        AlertDialog(
            onDismissRequest = { chooses = false },
            confirmButton = {},
            dismissButton = { TextButton({ chooses = false }) { Text(stringResource(R.string.cancel)) } },
            title = { Text(stringResource(R.string.when_title)) },
            text = {
                Column {
                    automatic.forEach { setting ->
                        RadioChoice(GitWords.autoSync(context, setting), repository.autoSync == setting) {
                            chooses = false
                            set(setting)
                        }
                    }
                }
            },
        )
    }
}
