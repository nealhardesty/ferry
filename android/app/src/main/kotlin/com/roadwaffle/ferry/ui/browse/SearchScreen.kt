package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.viewers.closesWithVault
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.ItemKind

data class SearchState(
    val query: String = "",
    val found: List<BrowseItem> = emptyList(),
    val searching: Boolean = false,
    val problem: Problem? = null,
)

/** Looks for a name in a folder and everything below it, as it is typed. */
class SearchModel(
    private val core: CoreInterface,
    private val locationId: Long,
    private val path: String,
) : ViewModel() {
    private val mutableState = MutableStateFlow(SearchState())
    val state: StateFlow<SearchState> = mutableState.asStateFlow()
    private var search: Job? = null

    fun setQuery(query: String) {
        search?.cancel()
        mutableState.value = SearchState(query = query)
        if (query.isBlank()) return
        search =
            viewModelScope.launch {
                delay(TYPING_MS)
                mutableState.update { it.copy(searching = true) }
                try {
                    val run = core.search(locationId, path, query.trim(), includeHidden = false)
                    try {
                        while (true) {
                            val batch = run.nextBatch() ?: break
                            mutableState.update { state ->
                                val gone = batch.retracted.toSet()
                                val more = batch.hits.map { it.item }.filterNot { it.isFerryInternal }
                                val all = (state.found.filterNot { it.path in gone } + more).distinctBy { it.path }
                                state.copy(found = all, problem = batch.error?.problem() ?: state.problem)
                            }
                            if (batch.done) break
                        }
                    } finally {
                        run.cancel()
                    }
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    mutableState.update { it.copy(problem = error.problem()) }
                }
                mutableState.update { it.copy(searching = false) }
            }
    }

    private companion object {
        const val TYPING_MS = 300L
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SearchScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onBack: () -> Unit,
    onFolder: (String) -> Unit,
    onView: (Long, String) -> Unit,
) {
    if (closesWithVault(ferry, locationId, isFile = false, onBack)) return
    val model = viewModel { SearchModel(ferry.core, locationId, path) }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val opener = rememberFileOpener(ferry, onView)
    val focus = remember { FocusRequester() }
    val here = if (path.isEmpty()) places.name(locationId) else lastName(path)
    Scaffold(topBar = {
        TopAppBar(
            title = {
                TextField(
                    state.query,
                    model::setQuery,
                    Modifier.fillMaxWidth().focusRequester(focus).testTag("query"),
                    placeholder = { Text(stringResource(R.string.search_in, here)) },
                    singleLine = true,
                )
            },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        Column(Modifier.padding(padding)) {
            if (state.searching) LinearProgressIndicator(Modifier.fillMaxWidth())
            state.problem?.let { ProblemRow(it) }
            if (state.query.isBlank()) {
                Note(stringResource(R.string.search_note))
            } else if (state.found.isEmpty() && !state.searching && state.problem == null) {
                EmptyState(R.drawable.ic_search, stringResource(R.string.search_none), null)
            }
            LazyColumn(Modifier.testTag("found")) {
                items(state.found, key = { it.path }) { item ->
                    Row(
                        title = item.name,
                        icon = item.icon(),
                        leading = { FileIcon(ferry.thumbnails, item) },
                        detail = parentPath(item.path).ifEmpty { places.name(locationId) },
                        onClick = {
                            if (item.kind == ItemKind.FOLDER) onFolder(item.path) else opener(item)
                        },
                    )
                }
            }
        }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}
