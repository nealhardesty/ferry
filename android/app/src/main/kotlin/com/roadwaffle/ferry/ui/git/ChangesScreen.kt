package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.PointedMenu
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RepoChange
import uniffi.ferry_ffi.RepoChangeKind
import uniffi.ferry_ffi.RepoDiscardPreview
import uniffi.ferry_ffi.RepoDiscarded

internal data class Changes(
    val staged: List<FileChange> = emptyList(),
    val unstaged: List<FileChange> = emptyList(),
    val discarded: List<RepoDiscarded> = emptyList(),
) {
    val conflicted = (staged + unstaged).any { it.kind == RepoChangeKind.CONFLICTED }

    companion object {
        private const val PAGE = 500u

        /** A file changed twice, once staged and once after, is in both lists. */
        fun of(changes: List<RepoChange>): Changes =
            Changes(
                staged = changes.mapNotNull { c -> c.staged?.let { FileChange(c.path, c.oldPath, it) } },
                unstaged =
                    changes.mapNotNull { c ->
                        val kind =
                            if (c.untracked) {
                                RepoChangeKind.ADDED.takeIf {
                                    c.staged == null || c.unstaged != null
                                }
                            } else {
                                c.unstaged
                            }
                        kind?.let { FileChange(c.path, null, it) }
                    },
            )

        suspend fun read(
            core: CoreInterface,
            id: Long,
        ): Changes {
            val all = mutableListOf<RepoChange>()
            while (true) {
                val page = core.repoChanges(id, all.size.toUInt(), PAGE)
                all += page.changes
                if (page.changes.isEmpty() || all.size >= page.total.toInt()) break
            }
            return of(all).copy(discarded = core.repoDiscarded(id))
        }
    }
}

/** A file that was given another name is put back under its old one, and not only taken away from the new. */
internal fun List<FileChange>.discardPaths(): List<String> = flatMap { listOfNotNull(it.path, it.oldPath) }.distinct()

private class DiscardAsk(
    val paths: List<String>,
    val preview: RepoDiscardPreview,
    /** The files it is about, by their names now. One that was given another name is two paths. */
    val files: List<String> = paths,
)

/** What changed since the last commit: to look at, stage, discard and commit (SPEC §11.1). */
@Composable
fun ChangesScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onDiff: (String, Boolean) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.RepoChanged && it.repoId == id }) { Changes.read(ferry.core, id) }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var message by remember { mutableStateOf(ferry.repositories.messages[id].orEmpty()) }
    var asks by remember { mutableStateOf<DiscardAsk?>(null) }
    val changes = state.value
    val busy = state.working || repositories.isBusy(id)
    val discard = { files: List<FileChange> ->
        val paths = files.discardPaths()
        // The core reads again what would go, so that the question says what is true now.
        model.act { asks = DiscardAsk(paths, ferry.core.repoDiscardPreview(id, paths), files.map { it.path }) }
    }
    Scaffold(
        topBar = {
            GitBar(stringResource(R.string.git_changes_title), onBack) {
                if (!changes?.unstaged.isNullOrEmpty()) {
                    ChangesMenu(enabled = !busy) { discard(changes.unstaged) }
                }
            }
        },
    ) { padding ->
        if (changes == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
            return@Scaffold
        }
        LazyColumn(Modifier.padding(padding).imePadding().testTag("changes"), contentPadding = readable()) {
            repositories.endings[id]?.let { item { Note(GitWords.ending(context, it)) } }
            if (changes.staged.isEmpty() && changes.unstaged.isEmpty()) {
                item { Nothing(R.string.git_changes_none, R.string.git_changes_none_body) }
            } else if (changes.conflicted) {
                item { Note(stringResource(R.string.git_changes_conflict), color = MaterialTheme.colorScheme.error) }
            } else {
                item {
                    CommitBox(
                        message,
                        onMessage = {
                            message = it
                            ferry.repositories.messages[id] = it
                        },
                        action = if (changes.staged.isEmpty()) R.string.git_commit_all else R.string.git_commit_staged,
                        enabled = message.isNotBlank() && !busy,
                    ) {
                        val first = if (changes.staged.isEmpty()) changes.unstaged.map { it.path } else emptyList()
                        model.act {
                            ferry.repositories.commit(id, first, message.trim())
                            // Asked for a name first, the message is still needed.
                            message = ferry.repositories.messages[id].orEmpty()
                        }
                    }
                }
            }
            if (changes.staged.isNotEmpty()) {
                fileSection(
                    title = R.string.git_staged,
                    all = R.string.git_unstage_all,
                    files = changes.staged,
                    enabled = !busy,
                    onAll = { paths -> model.act { ferry.core.repoUnstage(id, paths) } },
                    onOpen = { onDiff(it, true) },
                    onDiscard = { discard(listOf(it)) },
                ) { path ->
                    SymbolButton(R.drawable.ic_check_circle_filled, R.string.git_unstage) {
                        if (!busy) model.act { ferry.core.repoUnstage(id, listOf(path)) }
                    }
                }
            }
            if (changes.unstaged.isNotEmpty()) {
                fileSection(
                    title = if (changes.staged.isEmpty()) R.string.git_files else R.string.git_not_staged,
                    all = R.string.git_stage_all,
                    files = changes.unstaged,
                    enabled = !busy && !changes.conflicted,
                    onAll = { paths -> model.act { ferry.core.repoStage(id, paths) } },
                    onOpen = { onDiff(it, false) },
                    onDiscard = { discard(listOf(it)) },
                ) { path ->
                    SymbolButton(R.drawable.ic_radio_button_unchecked, R.string.git_stage) {
                        if (!busy && !changes.conflicted) model.act { ferry.core.repoStage(id, listOf(path)) }
                    }
                }
            }
            if (changes.discarded.isNotEmpty()) {
                item { SectionTitle(R.string.git_discarded) }
                items(changes.discarded, key = { "discarded-${it.id}" }) { kept ->
                    DiscardedRow(kept, enabled = !busy) {
                        model.act { ferry.core.repoRestoreDiscarded(id, kept.id) }
                    }
                }
            }
        }
    }
    asks?.let { ask -> DiscardDialog(ask, { asks = null }) { model.act { ferry.core.repoDiscard(id, ask.paths) } } }
    ProblemDialog(state.failed, model::failureSeen)
}

@Composable
private fun ChangesMenu(
    enabled: Boolean,
    onDiscardAll: () -> Unit,
) {
    var opens by remember { mutableStateOf(false) }
    Column {
        SymbolButton(R.drawable.ic_more_vert, R.string.more) { opens = true }
        DropdownMenu(opens, { opens = false }) {
            DropdownMenuItem(
                { Text(stringResource(R.string.git_discard)) },
                onClick = {
                    opens = false
                    onDiscardAll()
                },
                enabled = enabled,
            )
        }
    }
}

@Composable
private fun CommitBox(
    message: String,
    onMessage: (String) -> Unit,
    action: Int,
    enabled: Boolean,
    onCommit: () -> Unit,
) = Column(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
    verticalArrangement = Arrangement.spacedBy(8.dp),
) {
    OutlinedTextField(
        message,
        onMessage,
        Modifier.fillMaxWidth().testTag("git-message"),
        label = { Text(stringResource(R.string.git_message)) },
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        maxLines = 6,
    )
    Button(onCommit, Modifier.fillMaxWidth().testTag("git-commit"), enabled) { Text(stringResource(action)) }
}

private fun LazyListScope.fileSection(
    title: Int,
    all: Int,
    files: List<FileChange>,
    enabled: Boolean,
    onAll: (List<String>) -> Unit,
    onOpen: (String) -> Unit,
    onDiscard: (FileChange) -> Unit,
    mark: @Composable (String) -> Unit,
) {
    item(key = "title-$title") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            SectionTitle(title, Modifier.weight(1f))
            TextButton({ onAll(files.map { it.path }) }, Modifier.padding(end = 8.dp), enabled) {
                Text(stringResource(all))
            }
        }
    }
    // One path can be listed twice, as gone and as new: the list must not end Ferry for it.
    itemsIndexed(files, key = { at, file -> "$title-${file.path}-$at" }) { _, file ->
        var menu by remember { mutableStateOf(false) }
        Box {
            FileChangeRow(file, leading = { mark(file.path) }, onMenu = { menu = true }) { onOpen(file.path) }
            PointedMenu(menu, { menu = false }) {
                DropdownMenuItem(
                    { Text(stringResource(R.string.git_discard)) },
                    onClick = {
                        menu = false
                        onDiscard(file)
                    },
                    enabled = enabled,
                )
            }
        }
    }
}

@Composable
private fun DiscardedRow(
    kept: RepoDiscarded,
    enabled: Boolean,
    onRestore: () -> Unit,
) {
    val context = LocalContext.current
    com.roadwaffle.ferry.ui.common.Row(
        title = kept.files.joinToString(", ") { lastName(it) },
        icon = R.drawable.ic_undo,
        detail = ago(context, kept.discardedMs),
        trailing = { TextButton(onRestore, enabled = enabled) { Text(stringResource(R.string.git_put_back)) } },
    )
}

@Composable
private fun DiscardDialog(
    ask: DiscardAsk,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val count = ask.files.size
    val one = ask.files.singleOrNull()
    val preview = ask.preview
    ConfirmDialog(
        title =
            one?.let { stringResource(R.string.git_discard_one, lastName(it)) }
                ?: pluralStringResource(R.plurals.git_discard_many, count, count),
        body =
            listOfNotNull(
                stringResource(
                    R.string.git_discard_changed,
                ).takeIf { (preview.changed + preview.restored).isNotEmpty() },
                stringResource(R.string.git_discard_new).takeIf { preview.newFiles.isNotEmpty() },
            ).joinToString("\n\n"),
        confirm = stringResource(R.string.git_discard_confirm),
        destructive = true,
        onDismiss = onDismiss,
        onConfirm = onConfirm,
    )
}

/** The question before one file's changes are discarded, from its own screen. */
@Composable
internal fun DiscardOneDialog(
    path: String,
    preview: RepoDiscardPreview,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) = DiscardDialog(DiscardAsk(listOf(path), preview), onDismiss, onConfirm)
