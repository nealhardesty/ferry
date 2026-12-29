package com.roadwaffle.ferry.ui.syncs

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.FolderModel
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.ItemKind

/** Goes down into one location to choose a folder. Only folders are listed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderPicker(
    ferry: Ferry,
    locationId: Long,
    onBack: () -> Unit,
    start: String = "",
    confirm: String = stringResource(R.string.picker_use),
    onChoose: (String) -> Unit,
) {
    var path by rememberSaveable { mutableStateOf(start) }
    var makes by remember { mutableStateOf(false) }
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val model = viewModel(key = "pick-$locationId/$path") { FolderModel(ferry.core, ferry.events, locationId, path) }
    val state by model.state.collectAsStateWithLifecycle()
    val location = places.location(locationId)
    val onlyShares = path.isEmpty() && location != null && places.isShareTop(location)
    val up = { if (path.isEmpty()) onBack() else path = parentPath(path) }
    BackHandler(onBack = up)
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(if (path.isEmpty()) places.name(locationId) else lastName(path), maxLines = 1) },
                navigationIcon = { BackButton(up, inner = true) },
                actions = {
                    if (!onlyShares) {
                        SymbolButton(R.drawable.ic_create_new_folder, R.string.folder_new) { makes = true }
                    }
                },
            )
        },
        bottomBar = {
            Column(Modifier.navigationBarsPadding().padding(16.dp)) {
                if (onlyShares) {
                    Note(stringResource(R.string.picker_open_share))
                } else {
                    Button({ onChoose(path) }, Modifier.fillMaxWidth().testTag("use-folder")) {
                        Text(confirm)
                    }
                }
            }
        },
    ) { padding ->
        if (!state.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        val folders = state.items.filter { it.kind == ItemKind.FOLDER }
        LazyColumn(Modifier.padding(padding)) {
            state.problem?.let { item { ProblemRow(it) } }
            if (folders.isEmpty() && state.problem == null) item { Note(stringResource(R.string.picker_no_folders)) }
            items(folders, key = { it.path }) { folder ->
                Row(title = folder.name, icon = folder.icon(), onClick = { path = folder.path })
            }
        }
    }
    if (makes) {
        NameDialog(
            stringResource(R.string.folder_new_title),
            stringResource(R.string.folder_new),
            onDismiss = { makes = false },
            onName = model::newFolder,
        )
    }
    ProblemDialog(state.failed, model::failureSeen)
}
