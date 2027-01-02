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
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.BrowseSort
import uniffi.ferry_ffi.ConnectionState
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.FolderViewResolved
import uniffi.ferry_ffi.FolderViewSettings
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.LocationKind

/** A file that is to come into sight. Asked for again, it does so again. */
data class Sight(
    val path: String,
    val count: Int,
)

data class FolderState(
    val loaded: Boolean = false,
    val items: List<BrowseItem> = emptyList(),
    val refreshing: Boolean = false,
    val showHidden: Boolean = false,
    /** How this folder is shown, once it was read. */
    val view: FolderViewResolved? = null,
    /** Why this could not be read just now. With items, they are from last time. */
    val problem: Problem? = null,
    /** Why something the person did failed. */
    val failed: Problem? = null,
    /** How many files are not listed because they are hidden. Ferry's own are not counted: nobody is to see them. */
    val hidden: Int = 0,
    /** The room left where this folder is, when that is known. */
    val free: ULong? = null,
    /** False where nothing can be changed: what would change it is then not offered. */
    val writable: Boolean = true,
    /** The file that was looked for from elsewhere (Show in Folder), until something is opened. */
    val marked: String? = null,
    val sight: Sight? = null,
    /** One that was looked for here and is not here any more. */
    val notThere: String? = null,
) {
    /** What is listed is from last time, and [problem] says why. */
    val isOld: Boolean get() = problem != null && items.isNotEmpty()
}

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
    private var arranging: Job? = null

    /** The folders that are open in the Tree view. They stay open while a file of theirs is looked at. */
    internal val tree = FolderTree(core, locationId, viewModelScope) { (locationId to it) in named }

    /** Views that were chosen and are not kept yet: until then a page read meanwhile knows only the one before. */
    private var unkept = 0

    /** A file that is to be brought into sight and was not found yet. */
    private var wanted: String? = null

    /** Hidden files are listed for the sake of [wanted]. The switch of the location stays as it is. */
    private var hiddenToo = false
    private var sights = 0

    /** The marked one was found in the list of last time, and the store has yet to say that it is still there. */
    private var fromLastTime = false

    init {
        viewModelScope.launch { events.collect(::hear) }
        // The same folder in the other pane is shown so there too.
        viewModelScope.launch {
            arranged.collect { (by, location) ->
                if (by !== this@FolderModel && location == locationId && state.value.loaded) load(BrowseMode.CACHE_ONLY)
            }
        }
        viewModelScope.launch {
            state
                .mapNotNull { now -> now.view?.let { it.sort to now.showHidden } }
                .distinctUntilChanged()
                .collect { (sort, showHidden) -> tree.arrange(sort, showHidden) }
        }
        load(BrowseMode.CACHE_THEN_REFRESH)
        measure()
        viewModelScope.launch { quietly { core.noteRecent(locationId, path, isFolder = true) } }
    }

    private fun hear(event: Event) {
        tree.hear(event)
        when (event) {
            is Event.FolderChanged -> {
                if (isHere(event.locationId, event.path)) load(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.ListingRefreshed -> {
                if (isHere(event.locationId, event.path)) {
                    if (event.changed) load(BrowseMode.CACHE_ONLY)
                    mutableState.update { it.copy(refreshing = false, problem = null) }
                    if (!event.changed) seekUnlessLoading()
                }
            }

            is Event.ListingRefreshFailed -> {
                if (isHere(event.locationId, event.path)) {
                    fail(event.error)
                    seekUnlessLoading()
                }
            }

            is Event.Missed -> {
                load(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.SyncRunFinished -> {
                load(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.SettingChanged -> {
                // What a folder starts with, for one that has no view of its own.
                if (event.key.startsWith("appearance.")) load(BrowseMode.CACHE_ONLY)
            }

            is Event.ConnectionStateChanged -> {
                // Signed in again, or the server is back: what this folder says of it is no longer true.
                if (event.state == ConnectionState.OK && state.value.problem != null) {
                    viewModelScope.launch { quietly { if (isOn(event.connectionId)) load(BrowseMode.REFRESH) } }
                }
            }

            is Event.VaultLocked -> {
                viewModelScope.launch { quietly { if (isIn(event.vaultId)) forget() } }
            }

            is Event.VaultUnlocked -> {
                viewModelScope.launch { quietly { if (isIn(event.vaultId)) load(BrowseMode.REFRESH) } }
            }

            else -> {}
        }
    }

    /** The names in a vault leave the screen with its keys. */
    private fun forget() {
        loading?.cancel()
        tree.closeAll()
        mutableState.update { it.copy(items = emptyList(), marked = null, sight = null) }
        load(BrowseMode.REFRESH)
    }

    /** Brings a file into sight and marks it, however far down it is (SPEC §16.2). */
    fun bring(path: String) {
        wanted = path
        mutableState.update { it.copy(marked = null, notThere = null) }
        seekUnlessLoading()
    }

    /** While a listing comes in, the files here are the ones of before, and it seeks itself when it is whole. */
    private fun seekUnlessLoading() {
        if (loading?.isActive != true) seek()
    }

    /** Something was opened or ticked, and the mark has done its work. */
    fun unmark() = mutableState.update { it.copy(marked = null) }

    fun notThereSaid() = mutableState.update { it.copy(notThere = null) }

    /** Called whenever a listing is whole. */
    private fun seek() {
        val now = state.value
        val path =
            wanted ?: run {
                if (now.refreshing || now.marked == null) return
                if (now.items.none { it.path == now.marked }) {
                    // Deleted or renamed here, it is no news to anybody.
                    mutableState.update { it.copy(marked = null, notThere = now.marked.takeIf { fromLastTime }) }
                }
                fromLastTime = false
                return
            }
        if (!now.loaded) return
        when {
            now.items.any { it.path == path } -> {
                wanted = null
                fromLastTime = now.refreshing
                sights += 1
                mutableState.update { it.copy(marked = path, sight = Sight(path, sights)) }
            }

            now.hidden > 0 && !hiddenToo -> {
                hiddenToo = true
                load(BrowseMode.CACHE_ONLY)
            }

            // The store has not answered yet: the list is the one of last time.
            now.refreshing -> {}

            else -> {
                wanted = null
                // Of a folder that cannot be read just now nobody knows what is in it, and it says so itself.
                if (now.problem == null) mutableState.update { it.copy(notThere = path) }
                if (hiddenToo) {
                    hiddenToo = false
                    load(BrowseMode.CACHE_ONLY)
                }
            }
        }
    }

    private fun fail(error: Exception) =
        mutableState.update {
            it.copy(
                loaded = true,
                refreshing = false,
                problem = error.takeUnless(::isOnlyNamed)?.problem(),
                // A locked vault shows nothing of what it held (SPEC §10.5).
                items = if (error is FerryException.Locked) emptyList() else it.items,
            )
        }

    /** What the store says of itself: asked beside the files and never waited for. */
    private fun measure() {
        viewModelScope.launch {
            quietly {
                val writable = core.isWritable(locationId)
                mutableState.update { it.copy(writable = writable) }
            }
            quietly {
                // Room belongs to a share, so a list of shares has none to say.
                val free = core.locationUsageAt(locationId, path).available
                mutableState.update { it.copy(free = free) }
            }
        }
    }

    /** Whether this folder is on that connection, itself or as a vault that is kept there. */
    private suspend fun isOn(connection: Long): Boolean {
        val all = core.locations().associateBy { it.id }
        return generateSequence(all[locationId]) { all[it.parentLocationId] }.any { it.connectionId == connection }
    }

    private suspend fun isIn(vault: Long) =
        core.vaults().any { it.vault.id == vault && it.vault.locationId == locationId }

    private fun isHere(
        location: Long,
        folder: String,
    ) = location == locationId && folder == path

    /** The row or the cell that a keyboard is on. */
    internal var focused: (() -> Shown)? = null

    fun refresh() {
        mutableState.update { it.copy(refreshing = true) }
        load(BrowseMode.REFRESH)
        tree.reload(BrowseMode.REFRESH)
        measure()
    }

    /** Lists the folder a thing is in again: this one, or one that is open in the tree. */
    private fun loadAround(
        item: BrowseItem,
        mode: BrowseMode,
    ) {
        load(mode)
        tree.reload(parentPath(item.path), mode)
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
                                    showHidden = true.takeIf { hiddenToo },
                                    mode = if (first) mode else BrowseMode.CACHE_ONLY,
                                    offset = offset,
                                    limit = PAGE,
                                ),
                            )
                        // A sync's own trash is not for browsing, hidden files shown or not (SPEC §17.5).
                        items += page.items.filterNot { it.isFerryInternal }
                        offset = page.nextOffset
                        first = false
                        mutableState.update {
                            it.copy(
                                loaded = true,
                                items = items.toList(),
                                refreshing = page.refreshing,
                                // Listed for the moment, they say nothing of the switch.
                                showHidden = if (hiddenToo) it.showHidden else page.view.showHidden,
                                hidden = (page.hiddenCount.toInt() - page.hiddenFerryOwn.toInt()).coerceAtLeast(0),
                                view = if (unkept > 0) it.view else page.view,
                                problem = page.refreshError?.takeUnless(::isOnlyNamed)?.problem(),
                            )
                        }
                    }
                    seek()
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (error: Exception) {
                    fail(error)
                    seek()
                }
            }
    }

    /** A folder just named on a store that keeps none (S3) is not there until something is in it: it is empty. */
    private fun isOnlyNamed(error: Exception) = error is FerryException.NotFound && (locationId to path) in named

    /** Shows this folder in another order, and keeps it for this folder (SPEC §17.4). */
    fun setSort(sort: BrowseSort) {
        state.value.view?.let { setView(it.copy(sort = sort)) }
    }

    /** Shows this folder another way, and keeps that for this folder (SPEC §17.4). */
    fun setView(view: FolderViewResolved) {
        // At once: a second choice right after this one must begin from it (SPEC §27, 2026-12-23).
        mutableState.update { it.copy(view = view) }
        unkept += 1
        val before = arranging
        arranging =
            attempt {
                before?.join()
                try {
                    core.setFolderView(
                        locationId,
                        path,
                        FolderViewSettings(
                            view = view.view,
                            sortKey = view.sort.key,
                            sortDescending = view.sort.descending,
                            foldersFirst = view.sort.foldersFirst,
                            iconSize = view.iconSize,
                            showHidden = state.value.showHidden.takeIf { isForAll() },
                        ),
                    )
                } finally {
                    unkept -= 1
                    load(BrowseMode.CACHE_ONLY)
                }
                arranged.emit(this@FolderModel to locationId)
            }
    }

    /**
     * Whether what is kept here is the whole location's, its switch for hidden files too: at its top, and
     * anywhere in a vault. Left out there, the switch is reset; given anywhere else, it no longer counts here.
     */
    private suspend fun isForAll(): Boolean {
        if (path.isEmpty()) return true
        val all = core.locations().associateBy { it.id }
        return generateSequence(all[locationId]) { all[it.parentLocationId] }.any { it.kind == LocationKind.VAULT }
    }

    fun setShowHidden(show: Boolean) =
        attempt {
            core.setShowHidden(locationId, show)
            hiddenToo = false
            load(BrowseMode.CACHE_ONLY)
        }

    /** Makes a folder in this one. What it throws is for whoever asked for the name to say. */
    suspend fun newFolder(name: String): String {
        val made = childPath(path, name)
        core.createFolder(locationId, made)
        named += locationId to made
        return made
    }

    /** An empty file, ready to be filled by an app that can. */
    fun newFile(name: String) =
        attempt {
            core.newFile(locationId, path, name, ByteArray(0))
            load(BrowseMode.CACHE_THEN_REFRESH)
        }

    suspend fun rename(
        item: BrowseItem,
        name: String,
    ) {
        core.rename(item.locationId, item.path, childPath(parentPath(item.path), name))
    }

    /** The names beside an item, as far as they are known here. */
    fun namesBeside(item: BrowseItem): Set<String> =
        if (parentPath(item.path) == path) names() - item.name else emptySet()

    /** The names in this folder that are listed. */
    fun names(): Set<String> =
        state.value.items
            .map { it.name }
            .toSet()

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
        loadAround(item, BrowseMode.CACHE_THEN_REFRESH)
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
        loadAround(item, BrowseMode.CACHE_THEN_REFRESH)
    }

    fun setFavorite(
        item: BrowseItem,
        on: Boolean,
    ) = attempt {
        if (on) core.addFavourite(locationId, item.path) else core.removeFavourite(locationId, item.path)
        loadAround(item, BrowseMode.CACHE_ONLY)
    }

    /** This folder itself. */
    fun setFavoriteHere(on: Boolean) =
        attempt { if (on) core.addFavourite(locationId, path) else core.removeFavourite(locationId, path) }

    /** Does what this folder was asked for, and says it here when it cannot be begun. */
    fun trying(work: suspend () -> Unit) = attempt { work() }

    fun failureSeen() = mutableState.update { it.copy(failed = null) }

    private fun attempt(work: suspend () -> Unit): Job =
        viewModelScope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(failed = error.problem()) }
            }
        }

    private companion object {
        const val PAGE = 1000u

        /** Who changed the order of a folder, and in which location: in a vault it is one for all folders. */
        val arranged = MutableSharedFlow<Pair<FolderModel, Long>>()

        /** Folders made since Ferry was opened. */
        val named = mutableSetOf<Pair<Long, String>>()
    }
}
