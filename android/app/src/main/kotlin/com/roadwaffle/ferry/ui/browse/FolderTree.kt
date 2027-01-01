package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowsePage
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.BrowseSort
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.RepoMark
import java.util.concurrent.ConcurrentHashMap

/** What a folder that is open in the tree holds, as far as it was read. */
internal data class Branch(
    val items: List<BrowseItem> = emptyList(),
    /** Where the next page begins; `null` when all of it is here. */
    val next: UInt? = null,
    /** How many there are after that page. */
    val left: Int = 0,
    val loading: Boolean = true,
    /** Why it could not be listed. What was listed before stays above it. */
    val problem: Problem? = null,
    /** What Git says of them, by name. */
    val git: Map<String, RepoMark> = emptyMap(),
)

/** One line of the tree, in the order they stand. */
internal sealed interface TreeLine {
    /** A file's or a folder's path, as in a list; the others can be no path. */
    val key: String
    val depth: Int

    data class Item(
        val item: BrowseItem,
        override val depth: Int,
        val open: Boolean = false,
        val loading: Boolean = false,
        val git: RepoMark? = null,
    ) : TreeLine {
        override val key get() = item.path
    }

    data class More(
        val parent: String,
        override val depth: Int,
        val left: Int,
    ) : TreeLine {
        override val key get() = "$parent\u0000more"
    }

    data class Failed(
        val parent: String,
        override val depth: Int,
        val problem: Problem,
    ) : TreeLine {
        override val key get() = "$parent\u0000failed"
    }

    data class Empty(
        val parent: String,
        override val depth: Int,
    ) : TreeLine {
        override val key get() = "$parent\u0000empty"
    }
}

/** The folders that are open, by path, with what each holds. */
internal data class TreeState(
    val open: Map<String, Branch> = emptyMap(),
) {
    /** One flat list, so that only the lines on screen are ever made, however many there are. */
    fun lines(top: List<BrowseItem>): List<TreeLine> = buildList { add(top, 0, emptyMap()) }

    private fun MutableList<TreeLine>.add(
        items: List<BrowseItem>,
        depth: Int,
        git: Map<String, RepoMark>,
    ) {
        for (item in items) {
            val branch = if (item.opensInPlace) open[item.path] else null
            val waits = branch != null && branch.loading && branch.items.isEmpty()
            add(TreeLine.Item(item, depth, branch != null, waits, git[item.name]))
            if (branch == null) continue
            add(branch.items, depth + 1, branch.git)
            when {
                branch.problem != null -> add(TreeLine.Failed(item.path, depth + 1, branch.problem))
                branch.next != null -> add(TreeLine.More(item.path, depth + 1, branch.left))
                branch.items.isEmpty() && !branch.loading -> add(TreeLine.Empty(item.path, depth + 1))
            }
        }
    }

    /** A folder inside one that is open. */
    fun folder(path: String): BrowseItem? =
        open.values.firstNotNullOfOrNull { branch -> branch.items.firstOrNull { it.path == path && it.opensInPlace } }

    /** Without a folder, and without those open inside it. */
    fun without(path: String) = copy(open = open.filterKeys { it != path && !it.startsWith("$path/") })
}

/** What is not on this device opens from where it is, which is another place than this one. */
internal val BrowseItem.opensInPlace: Boolean get() = kind == ItemKind.FOLDER && source == null

/**
 * The Tree view (SPEC §17.4): folders open in place. One is listed only when it is opened, [PAGE] entries at a
 * time, sorted and with its hidden files as the folder on screen is.
 */
internal class FolderTree(
    private val core: CoreInterface,
    private val locationId: Long,
    private val scope: CoroutineScope,
    /** A folder just made on a store that keeps none until something is in it: it is empty, and not gone. */
    private val isOnlyNamed: (String) -> Boolean = { false },
) {
    private val mutableState = MutableStateFlow(TreeState())
    val state: StateFlow<TreeState> = mutableState.asStateFlow()
    private val loads = ConcurrentHashMap<String, Job>()

    @Volatile private var order: Pair<BrowseSort, Boolean>? = null

    /** Follows the folder on screen, or the tree would be sorted one way at its top and another inside. */
    fun arrange(
        sort: BrowseSort,
        showHidden: Boolean,
    ) {
        val now = sort to showHidden
        if (order == now) return
        order = now
        reload(BrowseMode.CACHE_ONLY)
    }

    fun toggle(path: String) = if (path in state.value.open) close(path) else open(path)

    fun open(path: String) {
        if (path in state.value.open) return
        mutableState.update { it.copy(open = it.open + (path to Branch())) }
        load(path, BrowseMode.CACHE_THEN_REFRESH)
    }

    /** What it held is forgotten, and asked for again when it is opened again. */
    fun close(path: String) {
        mutableState.update { it.without(path) }
        loads.keys.filter { it !in state.value.open }.forEach { loads.remove(it)?.cancel() }
    }

    fun closeAll() {
        mutableState.value = TreeState()
        loads.keys.toList().forEach { loads.remove(it)?.cancel() }
    }

    /** Lists the folders that are open again, those above before those inside them. */
    fun reload(mode: BrowseMode) =
        state.value.open.keys
            .sorted()
            .forEach { load(it, mode) }

    /** Lists one again, if it is open. */
    fun reload(
        path: String,
        mode: BrowseMode,
    ) {
        if (path in state.value.open) load(path, mode)
    }

    fun hear(event: Event) {
        when (event) {
            is Event.FolderChanged -> {
                if (event.locationId == locationId) reload(event.path, BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.ListingRefreshed -> {
                if (event.locationId != locationId) return
                if (event.changed) {
                    reload(event.path, BrowseMode.CACHE_ONLY)
                } else {
                    change(event.path) { it.copy(loading = false, problem = null) }
                }
            }

            is Event.ListingRefreshFailed -> {
                if (event.locationId == locationId) fail(event.path, event.error)
            }

            is Event.Missed, is Event.SyncRunFinished -> {
                reload(BrowseMode.CACHE_THEN_REFRESH)
            }

            is Event.RepoChanged -> {
                state.value.open.keys
                    .forEach { path -> scope.launch { mark(path) } }
            }

            else -> {}
        }
    }

    /** The next page of a folder that holds more than was read. */
    fun more(path: String) {
        val before = loads[path]
        loads[path] =
            scope.launch {
                try {
                    // After a look that is under way, which would put the folder back to what it was.
                    before?.join()
                    val from = state.value.open[path]?.next ?: return@launch
                    val page = page(path, BrowseMode.CACHE_ONLY, from)
                    change(path) { now ->
                        val known = now.items.map { it.path }.toSet()
                        now.copy(
                            items = now.items + page.items.filter { !it.isFerryInternal && it.path !in known },
                            next = page.nextOffset,
                            left = page.left,
                        )
                    }
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (error: Exception) {
                    fail(path, error)
                }
            }
    }

    private fun load(
        path: String,
        mode: BrowseMode,
    ) {
        val before = state.value.open[path] ?: return
        loads[path]?.cancel()
        change(path) { it.copy(loading = true, problem = null) }
        loads[path] =
            scope.launch {
                try {
                    // As far as it was read before: what a person scrolled through does not shrink under them.
                    val wanted = before.next ?: before.items.size.toUInt()
                    val items = mutableListOf<BrowseItem>()
                    var page = page(path, mode, 0u)
                    items += page.items
                    while (true) {
                        val next = page.nextOffset?.takeIf { it < wanted } ?: break
                        val problem = page.refreshError
                        val refreshing = page.refreshing
                        page =
                            page(
                                path,
                                BrowseMode.CACHE_ONLY,
                                next,
                            ).copy(refreshing = refreshing, refreshError = problem)
                        items += page.items
                    }
                    take(path, items.filterNot { it.isFerryInternal }, page)
                    scope.launch { mark(path) }
                } catch (stopped: CancellationException) {
                    throw stopped
                } catch (error: Exception) {
                    fail(path, error)
                }
            }
    }

    private suspend fun page(
        path: String,
        mode: BrowseMode,
        from: UInt,
    ): BrowsePage {
        val now = order
        return core.browse(
            BrowseRequest(
                locationId = locationId,
                path = path,
                sort = now?.first,
                showHidden = now?.second,
                mode = mode,
                offset = from,
                limit = PAGE,
            ),
        )
    }

    private val BrowsePage.left: Int get() = nextOffset?.let { (total.toInt() - it.toInt()).coerceAtLeast(1) } ?: 0

    private fun take(
        path: String,
        items: List<BrowseItem>,
        page: BrowsePage,
    ) = mutableState.update { state ->
        val branch = state.open[path] ?: return@update state
        val fresh =
            branch.copy(
                items = items,
                next = page.nextOffset,
                left = page.left,
                loading = page.refreshing,
                problem = page.refreshError?.problem(),
            )
        val now = state.copy(open = state.open + (path to fresh))
        // A folder in it that has gone cannot stay open. One that is on a page not read yet may be there.
        if (page.nextOffset != null) return@update now
        val there = items.filter { it.opensInPlace }.map { it.path }.toSet()
        now.open.keys
            .filter { it.startsWith("$path/") && "$path/${it.removePrefix("$path/").substringBefore('/')}" !in there }
            .fold(now, TreeState::without)
    }

    private suspend fun mark(path: String) =
        quietly {
            val marks =
                core
                    .repoMarks(locationId, path)
                    ?.marks
                    .orEmpty()
                    .associate { it.name to it.mark }
            change(path) { it.copy(git = marks) }
        }

    private fun fail(
        path: String,
        error: Exception,
    ) {
        when {
            error is FerryException.NotFound && isOnlyNamed(path) -> {
                change(path) { Branch(loading = false) }
            }

            // Gone, or behind a lock: nothing of it is shown.
            error is FerryException.NotFound || error is FerryException.Locked -> {
                close(path)
            }

            else -> {
                change(path) { it.copy(loading = false, problem = error.problem()) }
            }
        }
    }

    private fun change(
        path: String,
        how: (Branch) -> Branch,
    ) = mutableState.update { state ->
        val branch = state.open[path] ?: return@update state
        state.copy(open = state.open + (path to how(branch)))
    }

    private companion object {
        const val PAGE = 200u
    }
}
