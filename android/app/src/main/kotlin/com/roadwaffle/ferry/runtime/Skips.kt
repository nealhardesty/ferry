package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncSide

/** Something in a folder, and the syncs it is inside. */
data class SkipItem(
    val locationId: Long,
    val path: String,
    val isFolder: Boolean,
    /** Each sync once, with the path as that sync knows it. */
    val carried: List<Carried>,
) {
    val name: String get() = lastName(path)
}

/** Asked before a folder is left out, where the answer changes something. */
data class SkipRequest(
    val item: SkipItem,
    /** Syncs that have this very folder as a side: a file in it would stop everything they sync. */
    val whole: List<SyncOverview>,
    val why: Why,
) {
    enum class Why { SEVERAL_SYNCS, READ_ONLY }
}

/** What removing the copies comes to, before and after. */
data class CopiesRequest(
    val item: SkipItem,
    /** A file is left out with the same answer that says what becomes of its copies. */
    val leavesOut: Boolean,
    /** Every sync that has the file; [item] has the one that was chosen, or all of them. */
    val among: List<Carried> = item.carried,
    /** How many there are and how large, once they have been counted. */
    val files: ULong? = null,
    val bytes: ULong? = null,
    val counting: Boolean = true,
    val working: Boolean = false,
    val outcome: CopiesOutcome? = null,
)

data class CopiesOutcome(
    val removed: ULong,
    val freed: ULong,
    /** Those that hold something the first folder does not. */
    val kept: List<String>,
)

/** Said at the foot of the screen, and taken away again. */
sealed interface SkipNotice {
    data class Left(
        val item: SkipItem,
        /** Only where nothing else left it out before: Undo takes away whatever does. */
        val canUndo: Boolean,
    ) : SkipNotice

    data class Back(
        val name: String,
    ) : SkipNotice

    /** The copies are gone; for when the question was closed before. */
    data class Removed(
        val outcome: CopiesOutcome,
    ) : SkipNotice
}

/** What was asked to sync again, and the folder above it that is left out. */
data class StillInside(
    val name: String,
    val above: String,
)

data class SkipState(
    val notice: SkipNotice? = null,
    val request: SkipRequest? = null,
    val copies: CopiesRequest? = null,
    val still: StillInside? = null,
    val problem: Problem? = null,
    /** Grows with every change, so that what lists them reads again. */
    val changes: Int = 0,
)

/**
 * Don't Sync This (SPEC §6.15, D-20). One tap puts a `.syncignore` in a folder, on the side that is looked at, and
 * every sync that has the folder leaves it alone on both sides. The copies stay. It is asked about first in two cases:
 * where several syncs have it, and where no file can be written. A file has nothing to put a note in: Ferry remembers
 * it, and asks what becomes of its copies.
 */
class Skips(
    private val core: CoreInterface,
    private val places: Places,
    private val syncs: Syncs,
    private val scope: CoroutineScope,
    /** What else is said at the foot of the screen makes room. */
    private val onNotice: () -> Unit = {},
) {
    private val mutableState = MutableStateFlow(SkipState())
    val state: StateFlow<SkipState> = mutableState.asStateFlow()

    private fun item(
        locationId: Long,
        path: String,
        isFolder: Boolean,
    ) = SkipItem(
        locationId,
        path,
        isFolder,
        syncs.state.value
            .carrying(places.state.value, locationId, path)
            .filter { it.path.isNotEmpty() }
            .distinctBy { it.sync.sync.id },
    )

    fun start(
        locationId: Long,
        path: String,
        isFolder: Boolean,
    ) = attempt {
        val item = item(locationId, path, isFolder)
        if (item.carried.isEmpty()) return@attempt
        if (!isFolder) return@attempt ask(item, leavesOut = true)
        // Only the syncs that a file in it would change something for.
        val open = item.carried.filterNot { isLeftOut(it) }
        val whole =
            syncs.state.value
                .carrying(places.state.value, locationId, path)
                .filter { it.path.isEmpty() }
                .map { it.sync }
        if (open.size + whole.size > 1) {
            val request = SkipRequest(item.copy(carried = open), whole, SkipRequest.Why.SEVERAL_SYNCS)
            mutableState.update { it.copy(request = request) }
        } else {
            leaveByFile(item.copy(carried = open.ifEmpty { item.carried.take(1) }))
        }
    }

    /** In every sync that has it: a file is put in the folder. */
    fun everywhere(request: SkipRequest) =
        attempt {
            mutableState.update { it.copy(request = null) }
            leaveByFile(request.item)
        }

    /** In one sync alone, or where no file can be written: Ferry remembers it. */
    fun only(
        request: SkipRequest,
        carried: Carried,
    ) = attempt {
        mutableState.update { it.copy(request = null) }
        val item = request.item.copy(carried = listOf(carried))
        val clean = isClean(item)
        core.exclude(carried.sync.sync.id, carried.pairId, carried.path, isFolder = true, removeCopies = false)
        left(item, clean)
    }

    /** One file whatever the number of syncs; each is told, so that its list shows the folder at once. */
    private suspend fun leaveByFile(item: SkipItem) {
        val clean = isClean(item)
        try {
            item.carried.forEach { core.skipFolder(it.sync.sync.id, it.pairId, it.path) }
        } catch (refused: FerryException) {
            if (refused.detail().code != READ_ONLY) throw refused
            val request = SkipRequest(item, emptyList(), SkipRequest.Why.READ_ONLY)
            return mutableState.update { it.copy(request = request) }
        }
        left(item, clean)
    }

    private suspend fun left(
        item: SkipItem,
        canUndo: Boolean,
    ) {
        changed()
        say(SkipNotice.Left(item, canUndo))
    }

    fun undo(item: SkipItem) =
        attempt {
            mutableState.update { it.copy(notice = null) }
            item.carried.forEach { core.unskipFolder(it.sync.sync.id, it.pairId, it.path) }
            changed()
            say(SkipNotice.Back(item.name))
        }

    /** Sync This Again (SPEC §17.1): takes back whatever leaves it out, in each sync it is inside. */
    fun again(
        locationId: Long,
        path: String,
        isFolder: Boolean,
    ) = attempt {
        val item = item(locationId, path, isFolder)
        var still: String? = null
        for (carried in item.carried) {
            val sync = carried.sync.sync.id
            if (isFolder) {
                core.unskipFolder(sync, carried.pairId, carried.path).stillInside?.let { still = it }
            } else {
                core.exclusions(sync).filter { it.path == carried.path }.forEach { core.include(it.id) }
                above(carried)?.let { still = it }
            }
        }
        mutableState.update { now -> now.copy(notice = null, still = still?.let { StillInside(item.name, it) }) }
        changed()
    }

    /** The same from a sync's own list, where a row is about one side. */
    suspend fun again(
        syncId: Long,
        pairId: Long?,
        path: String,
    ) {
        val above = core.unskipFolder(syncId, pairId, path).stillInside
        mutableState.update { now ->
            now.copy(notice = null, still = above?.let { StillInside(lastName(path), it) })
        }
        changed()
    }

    /** Asks what becomes of the copies, and counts them meanwhile. */
    fun ask(
        item: SkipItem,
        leavesOut: Boolean,
        among: List<Carried> = item.carried,
    ) {
        mutableState.update { it.copy(notice = null, copies = CopiesRequest(item, leavesOut, among)) }
        scope.launch {
            var files = 0uL
            var bytes = 0uL
            var known = true
            for ((location, path) in item.copies()) {
                try {
                    val size = core.measure(location, listOf(path))
                    files += size.files
                    bytes += size.bytes
                } catch (error: Exception) {
                    if (error.isCancelled()) throw error
                    // Nothing was ever copied there.
                    if (error !is FerryException.NotFound) known = false
                }
            }
            onRequest(item) {
                it.copy(counting = false, files = files.takeIf { known }, bytes = bytes.takeIf { known })
            }
        }
    }

    /** Which of several syncs leaves the file out; `null` is every one. Its copies are counted again. */
    fun choose(carried: Carried?) {
        val request = state.value.copies?.takeIf { !it.working && it.outcome == null } ?: return
        val chosen = request.item.copy(carried = carried?.let(::listOf) ?: request.among)
        if (chosen != request.item) ask(chosen, request.leavesOut, request.among)
    }

    /** Where the copies are: in the one folder the item is in, or, seen from the first folder, in every other. */
    private fun SkipItem.copies(): List<Pair<Long, String>> =
        carried.flatMap { carried ->
            carried.sync.targets
                .filter { carried.pairId == null || it.pairId == carried.pairId }
                .map { it.locationId to carried.path }
        }

    /** Leaves a file out and lets its copies be. */
    fun keepCopies() {
        val request = state.value.copies ?: return
        attempt {
            mutableState.update { it.copy(copies = null) }
            val clean = isClean(request.item)
            request.item.carried.forEach {
                core.exclude(it.sync.sync.id, it.pairId, it.path, request.item.isFolder, removeCopies = false)
            }
            left(request.item, clean)
        }
    }

    /**
     * Deletes the copies, without trash: the point is the space. The core checks each against the first folder's and
     * keeps, and names, what it cannot show to be the same. What is in the first folder is never touched.
     */
    fun removeCopies() {
        val request = state.value.copies?.takeIf { !it.working && it.outcome == null } ?: return
        val item = request.item
        onRequest(item) { it.copy(working = true) }
        attempt(onFailed = { onRequest(item) { it.copy(working = false) } }) {
            var all = CopiesOutcome(0u, 0u, emptyList())
            for (carried in item.carried) {
                val sync = carried.sync.sync.id
                all =
                    if (request.leavesOut) {
                        core.exclude(sync, carried.pairId, carried.path, item.isFolder, removeCopies = true).let {
                            CopiesOutcome(all.removed + it.removed, all.freed + it.freed, all.kept + it.kept)
                        }
                    } else {
                        core.removeSkippedCopies(sync, carried.pairId, carried.path).let {
                            CopiesOutcome(all.removed + it.removed, all.freed + it.freed, all.kept + it.kept)
                        }
                    }
            }
            changed()
            if (state.value.copies?.item == item) {
                onRequest(item) { it.copy(working = false, outcome = all) }
            } else {
                say(SkipNotice.Removed(all))
            }
        }
    }

    private fun onRequest(
        item: SkipItem,
        change: (CopiesRequest) -> CopiesRequest,
    ) = mutableState.update { now ->
        now.copy(copies = now.copies?.let { if (it.item == item) change(it) else it })
    }

    fun closeRequest() = mutableState.update { it.copy(request = null) }

    fun closeCopies() = mutableState.update { it.copy(copies = null) }

    fun closeNotice(notice: SkipNotice) =
        mutableState.update { if (it.notice === notice) it.copy(notice = null) else it }

    fun stillSeen() = mutableState.update { it.copy(still = null) }

    fun problemSeen() = mutableState.update { it.copy(problem = null) }

    private suspend fun changed() {
        syncs.reload()
        mutableState.update { it.copy(changes = it.changes + 1) }
    }

    private fun say(notice: SkipNotice) {
        onNotice()
        mutableState.update { it.copy(notice = notice) }
    }

    /** Whether it is left out already, by itself or with a folder above it. */
    private suspend fun isLeftOut(carried: Carried): Boolean =
        leftOutBy(carried).any { carried.path == it || carried.path.startsWith("$it/") }

    private suspend fun above(carried: Carried): String? =
        leftOutBy(carried).firstOrNull { carried.path.startsWith("$it/") }

    /** The folders that this side of the sync leaves out. */
    private suspend fun leftOutBy(carried: Carried): List<String> {
        val sync = carried.sync.sync.id
        val byFile = core.skippedFolders(sync).filter { it.side == SyncSide.HUB || it.pairId == carried.pairId }
        val byFerry =
            core.exclusions(sync).filter { it.isFolder && (it.pairId == null || it.pairId == carried.pairId) }
        return byFile.map { it.path } + byFerry.map { it.path }
    }

    /** Whether nothing leaves it out yet, on any side. */
    private suspend fun isClean(item: SkipItem): Boolean =
        item.carried.none { carried ->
            val sync = carried.sync.sync.id
            core.skippedFolders(sync).any { it.path == carried.path } ||
                core.exclusions(sync).any { it.path == carried.path }
        }

    private fun attempt(
        onFailed: () -> Unit = {},
        work: suspend () -> Unit,
    ) {
        scope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                onFailed()
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    private companion object {
        const val READ_ONLY = "sync.skip.read-only"
    }
}
