package com.roadwaffle.ferry.ui.browse

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.runtime.Carried
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.childPath
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.OpenFileJobInterface
import uniffi.ferry_ffi.WorkingCopy

data class FolderState(
    val loaded: Boolean = false,
    val items: List<BrowseItem> = emptyList(),
    val refreshing: Boolean = false,
    val showHidden: Boolean = false,
    /** Why this could not be read just now. With items, they are from last time. */
    val problem: Problem? = null,
    /** Why something the person did failed. */
    val failed: Problem? = null,
    /** The file being fetched so that it can be opened. */
    val opening: String? = null,
)

/** One folder, from the core's cache at once and then from where it is. */
class FolderModel(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    val locationId: Long,
    val path: String,
) : ViewModel() {
    private val mutableState = MutableStateFlow(FolderState())
    val state: StateFlow<FolderState> = mutableState.asStateFlow()
    private var loading: Job? = null
    private var fetch: OpenFileJobInterface? = null

    init {
        viewModelScope.launch { events.collect(::hear) }
        load(BrowseMode.CACHE_THEN_REFRESH)
        viewModelScope.launch { quietly { core.noteRecent(locationId, path, isFolder = true) } }
    }

    private fun hear(event: Event) {
        when (event) {
            is Event.FolderChanged -> {
                if (isHere(event.locationId, event.path)) load(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.ListingRefreshed -> {
                if (isHere(event.locationId, event.path)) {
                    if (event.changed) load(BrowseMode.CACHE_ONLY)
                    mutableState.update { it.copy(refreshing = false, problem = null) }
                }
            }

            is Event.ListingRefreshFailed -> {
                if (isHere(event.locationId, event.path)) {
                    mutableState.update { it.copy(refreshing = false, problem = event.error.problem()) }
                }
            }

            is Event.Missed -> {
                load(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.SyncRunFinished -> {
                load(BrowseMode.CACHE_THEN_REFRESH)
            }

            else -> {
                Unit
            }
        }
    }

    private fun isHere(
        location: Long,
        folder: String,
    ) = location == locationId && folder == path

    fun refresh() {
        mutableState.update { it.copy(refreshing = true) }
        load(BrowseMode.REFRESH)
    }

    private fun load(mode: BrowseMode) {
        loading?.cancel()
        loading =
            viewModelScope.launch {
                try {
                    val items = mutableListOf<BrowseItem>()
                    var offset: UInt? = 0u
                    var first = true
                    while (offset != null) {
                        val page =
                            core.browse(
                                BrowseRequest(
                                    locationId = locationId,
                                    path = path,
                                    sort = null,
                                    showHidden = null,
                                    mode = if (first) mode else BrowseMode.CACHE_ONLY,
                                    offset = offset,
                                    limit = PAGE,
                                ),
                            )
                        items += page.items
                        offset = page.nextOffset
                        first = false
                        mutableState.update {
                            it.copy(
                                loaded = true,
                                items = items.toList(),
                                refreshing = page.refreshing,
                                showHidden = page.view.showHidden,
                                problem = page.refreshError?.problem(),
                            )
                        }
                    }
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (error: Exception) {
                    mutableState.update { it.copy(loaded = true, refreshing = false, problem = error.problem()) }
                }
            }
    }

    fun setShowHidden(show: Boolean) =
        attempt {
            core.setShowHidden(locationId, show)
            load(BrowseMode.CACHE_ONLY)
        }

    fun newFolder(name: String) = attempt { core.createFolder(locationId, childPath(path, name)) }

    fun rename(
        item: BrowseItem,
        name: String,
    ) = attempt { core.rename(locationId, item.path, childPath(parentPath(item.path), name)) }

    fun delete(item: BrowseItem) =
        attempt { core.delete(locationId, item.path, recursive = item.kind == ItemKind.FOLDER).wait() }

    /** Leaves a folder or a file out of a sync; its copies stay (SPEC §6.15). */
    fun dontSync(
        item: BrowseItem,
        carried: Carried,
    ) = attempt {
        val sync = carried.sync.sync.id
        if (item.kind == ItemKind.FOLDER) {
            try {
                core.skipFolder(sync, carried.pairId, carried.path)
            } catch (refused: FerryException) {
                // No file can be put there: Ferry remembers it instead.
                if (refused.detail().code != "sync.skip.read-only") throw refused
                core.exclude(sync, carried.pairId, carried.path, isFolder = true, removeCopies = false)
            }
        } else {
            core.exclude(sync, carried.pairId, carried.path, isFolder = false, removeCopies = false)
        }
        load(BrowseMode.CACHE_THEN_REFRESH)
    }

    fun syncAgain(
        item: BrowseItem,
        carried: Carried,
    ) = attempt {
        val sync = carried.sync.sync.id
        if (item.kind == ItemKind.FOLDER) {
            core.unskipFolder(sync, null, carried.path)
        } else {
            core.exclusions(sync).filter { it.path == carried.path }.forEach { core.include(it.id) }
        }
        load(BrowseMode.CACHE_THEN_REFRESH)
    }

    fun setFavorite(
        item: BrowseItem,
        on: Boolean,
    ) = attempt {
        if (on) core.addFavourite(locationId, item.path) else core.removeFavourite(locationId, item.path)
        load(BrowseMode.CACHE_ONLY)
    }

    /** Fetches a file if it has to be, then hands it over to be shown. */
    fun open(
        item: BrowseItem,
        onReady: (WorkingCopy) -> Unit,
    ) {
        if (state.value.opening != null) return
        mutableState.update { it.copy(opening = item.name) }
        attempt {
            try {
                val job = core.openFile(locationId, item.path).also { fetch = it }
                val copy = job.wait()
                quietly { core.noteRecent(locationId, item.path, isFolder = false) }
                onReady(copy)
            } finally {
                fetch = null
                mutableState.update { it.copy(opening = null) }
            }
        }
    }

    fun stopOpening() {
        fetch?.cancel()
    }

    fun failureSeen() = mutableState.update { it.copy(failed = null) }

    private fun attempt(work: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(failed = error.problem()) }
            }
        }
    }

    override fun onCleared() = stopOpening()

    private companion object {
        const val PAGE = 1000u
    }
}
