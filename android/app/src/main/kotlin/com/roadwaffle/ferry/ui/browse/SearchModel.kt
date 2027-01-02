package com.roadwaffle.ferry.ui.browse

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event

data class SearchState(
    val query: String = "",
    /** In the whole location, and not only in the folder it was begun in. */
    val everywhere: Boolean = false,
    val found: List<BrowseItem> = emptyList(),
    val searching: Boolean = false,
    /** Somebody ended it: what was found until then stays. */
    val stopped: Boolean = false,
    /** Why a part could not be searched. */
    val problem: Problem? = null,
)

/** Looks for a name in a folder and everything below it, as it is typed. */
class SearchModel(
    private val core: CoreInterface,
    private val locationId: Long,
    private val path: String,
    /** As in the folder it was begun in: what is not shown there is not found either. */
    private val includeHidden: Boolean = false,
    events: Flow<Event> = emptyFlow(),
) : ViewModel() {
    private val mutableState = MutableStateFlow(SearchState())
    val state: StateFlow<SearchState> = mutableState.asStateFlow()
    private var search: Job? = null

    init {
        viewModelScope.launch {
            events.collect { event ->
                // Something that was found has been renamed, moved or deleted, perhaps from here.
                if (event is Event.FolderChanged && event.locationId == locationId) look(again = true)
            }
        }
    }

    fun setQuery(query: String) {
        mutableState.update { SearchState(query, it.everywhere) }
        look()
    }

    fun setEverywhere(everywhere: Boolean) {
        if (everywhere == state.value.everywhere) return
        mutableState.update { SearchState(it.query, everywhere) }
        look()
    }

    fun stop() {
        search?.cancel()
        mutableState.update { it.copy(searching = false, stopped = true) }
    }

    /** Searches. [again] keeps what is shown until the new answer is whole, so that no row jumps. */
    private fun look(again: Boolean = false) {
        val now = state.value
        // One that somebody ended is not begun again behind their back.
        if (again && (now.searching || now.stopped)) return
        search?.cancel()
        if (now.query.isBlank()) return
        search =
            viewModelScope.launch {
                delay(TYPING_MS)
                if (!again) mutableState.update { it.copy(searching = true) }
                var found = emptyList<BrowseItem>()
                var problem: Problem? = null
                try {
                    val run =
                        core.search(locationId, if (now.everywhere) "" else path, now.query.trim(), includeHidden)
                    try {
                        while (true) {
                            val batch = run.nextBatch() ?: break
                            val gone = batch.retracted.toSet()
                            val more = batch.hits.map { it.item }.filterNot { it.isFerryInternal }
                            found = (found.filterNot { it.path in gone } + more).distinctBy { it.path }
                            problem = batch.error?.problem() ?: problem
                            if (!again) mutableState.update { it.copy(found = found, problem = problem) }
                            if (batch.done) break
                        }
                    } finally {
                        run.cancel()
                    }
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    problem = error.problem()
                }
                mutableState.update { it.copy(found = found, problem = problem, searching = false) }
            }
    }

    private companion object {
        const val TYPING_MS = 300L
    }
}
