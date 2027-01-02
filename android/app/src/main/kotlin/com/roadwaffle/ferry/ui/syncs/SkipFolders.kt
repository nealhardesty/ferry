package com.roadwaffle.ferry.ui.syncs

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.FolderModel
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.childPath
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.ItemKind

/**
 * The folders inside a new sync's first folder, each with a switch (SPEC §6.15). Paths in
 * [skipped] are inside that folder. Nothing is written before Start Syncing.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SkipFolders(
    ferry: Ferry,
    first: SyncFolder.Existing,
    skipped: Set<String>,
    onSkip: (String, Boolean) -> Unit,
    onBack: () -> Unit,
) {
    var inside by rememberSaveable { mutableStateOf("") }
    val here = if (inside.isEmpty()) first.path else childPath(first.path, inside)
    val model =
        viewModel(key = "skip-${first.locationId}/$here") {
            FolderModel(ferry.core, ferry.events, first.locationId, here)
        }
    val state by model.state.collectAsStateWithLifecycle()
    val folders = state.items.filter { it.kind == ItemKind.FOLDER && !it.isFerryInternal }
    var already by remember { mutableStateOf<Set<String>>(emptySet()) }
    LaunchedEffect(folders.map { it.path }) {
        if (folders.isNotEmpty()) {
            quietly { already = already + ferry.core.alreadySkipped(first.locationId, folders.map { it.path }) }
        }
    }
    val up = { if (inside.isEmpty()) onBack() else inside = parentPath(inside) }
    BackHandler(onBack = up)
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        if (inside.isEmpty()) stringResource(R.string.skip_title) else lastName(inside),
                        maxLines = 1,
                    )
                },
                navigationIcon = { BackButton(up, inner = true) },
            )
        },
        bottomBar = {
            Button(
                onBack,
                Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp),
            ) { Text(stringResource(R.string.done)) }
        },
    ) { padding ->
        if (!state.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        LazyColumn(Modifier.padding(padding).testTag("skip-folders"), contentPadding = readable()) {
            item { Note(stringResource(R.string.skip_note)) }
            state.problem?.let { item { ProblemRow(it) } }
            if (folders.isEmpty() && state.problem == null) item { Note(stringResource(R.string.picker_no_folders)) }
            items(folders, key = { it.path }) { folder ->
                val path = childPath(inside, folder.name)
                val byFile = folder.path in already
                val syncs = !byFile && path !in skipped
                Row(
                    title = folder.name,
                    icon = R.drawable.ic_folder,
                    detail = if (byFile) stringResource(R.string.skip_already) else null,
                    // A skipped folder takes everything in it along: there is nothing to choose inside.
                    onClick = if (syncs) ({ inside = path }) else null,
                    trailing = {
                        Switch(
                            syncs,
                            { onSkip(path, !it) },
                            Modifier.testTag("skip-${folder.name}").semantics { contentDescription = folder.name },
                            enabled = !byFile,
                        )
                    },
                )
            }
        }
    }
}
