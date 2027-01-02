package com.roadwaffle.ferry.runtime

import android.annotation.SuppressLint
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncOverview
import java.io.File
import java.io.IOException
import java.util.UUID

/** Which of the two places on this phone a folder can go to. */
enum class FolderWay { SHOW, HIDE }

data class FolderMovesState(
    /** The location whose folder is on its way. */
    val moving: Long? = null,
    val done: Long = 0,
    val total: Long = 0,
    /** The location that arrived, and which way it went. */
    val arrived: Pair<Long, FolderWay>? = null,
    val problem: Problem? = null,
    /** The location the problem is about. */
    val failed: Long? = null,
)

/**
 * Takes a sync's folder from where only Ferry sees it to the folder Ferry in the phone's storage, or back
 * (SPEC §19.6). The two are different storages on Android, so the files are copied, read back, and only then removed
 * from where they were. What is going on is written down first: when it is cut off, the next start goes on with it.
 *
 * The location keeps its number, and so its syncs keep their history and what they leave out. Nothing tells the core
 * that the folder is another one (on Android it has no ID, SPEC §6.19), so a file missing from the new place would be
 * taken for deleted: the place is switched only when every file is there, with its time.
 */
class FolderMoves(
    private val core: CoreInterface,
    private val places: Places,
    private val storage: DeviceStorage,
    private val folders: AppFolders,
    private val scope: CoroutineScope,
    private val files: CoroutineDispatcher = Dispatchers.IO,
) {
    private val mutableState = MutableStateFlow(FolderMovesState())
    val state: StateFlow<FolderMovesState> = mutableState.asStateFlow()
    private val one = Mutex()
    private val shown get() = File(storage.root, Places.OWN_FOLDER)

    /** Goes on with one that was cut off, as soon as Ferry may use the phone's storage. */
    fun begin() {
        scope.launch {
            places.state
                .map { it.storageAllowed }
                .distinctUntilChanged()
                .filter { it }
                .collect { resume() }
        }
    }

    /**
     * Which way a location can go, if either: one that only Ferry sees can be shown, and one that was shown can be
     * hidden again. Not a folder inside another place, nor one that a vault, a repository or another location needs
     * where it is.
     */
    fun way(
        location: LocationRecord,
        known: PlacesState,
    ): FolderWay? {
        if (location.kind != LocationKind.DEVICE || location.hidden || !known.storageAllowed) return null
        if (location.id in known.repositories ||
            known.vaults.any { it.vault.storageLocationId == location.id }
        ) {
            return null
        }
        val folder = File(location.path)
        val needed =
            known.all.any { other ->
                other.id != location.id && other.parentLocationId != location.id &&
                    other.kind == LocationKind.DEVICE && File(other.path).startsWith(folder)
            }
        return when {
            needed -> null
            folder.parentFile == folders.hidden -> FolderWay.SHOW
            folder.parentFile == shown -> FolderWay.HIDE
            else -> null
        }
    }

    fun move(
        location: LocationRecord,
        way: FolderWay,
    ) {
        if (state.value.moving != null) return
        mutableState.value = FolderMovesState(moving = location.id)
        scope.launch { tell(location.id, way) { one.withLock { start(location, way) } } }
    }

    fun seen() = mutableState.update { if (it.moving == null) FolderMovesState() else it }

    internal suspend fun resume() =
        one.withLock {
            val move = read() ?: return@withLock
            mutableState.value = FolderMovesState(moving = move.location)
            tell(move.location, move.way) { carry(move) }
        }

    private suspend fun tell(
        id: Long,
        way: FolderWay,
        work: suspend () -> Unit,
    ) {
        val problem =
            try {
                work()
                null
            } catch (error: IOException) {
                Problem(R.string.move_failed, R.string.move_failed_advice, "app.folder-move")
            } catch (error: NoRoom) {
                Problem(R.string.move_no_room, R.string.move_no_room_advice, "app.folder-move.full")
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                error.problem()
            }
        mutableState.value =
            FolderMovesState(arrived = (id to way).takeIf { problem == null }, problem = problem, failed = id)
        places.reload()
    }

    private suspend fun start(
        location: LocationRecord,
        way: FolderWay,
    ) {
        if (way == FolderWay.SHOW) places.phone()
        val parent = if (way == FolderWay.SHOW) shown else folders.hidden
        val from = File(location.path)
        val taken = core.locations().map { it.path }.toSet()
        val name = FolderNames.free(from.name) { File(parent, it).let { at -> at.exists() || at.path in taken } }
        val syncs = core.syncs().filter { location.id in it.ends }
        carry(
            FolderMove(
                id = UUID.randomUUID().toString().take(ID),
                location = location.id,
                way = way,
                from = from.path,
                to = File(parent, name).path,
                syncs = syncs.filter { it.sync.settings.enabled }.map { it.sync.id },
            ).also { write(it) },
        )
    }

    /** From wherever it was cut off: each part finds done what is done. */
    @SuppressLint("UsableSpace") // What Android could free by clearing caches is not counted on.
    private suspend fun carry(move: FolderMove) {
        rest(move)
        val from = File(move.from)
        val to = File(move.to)
        val carrier = FolderCarrier(from, to, move.id)
        carrier.onDone = { done -> mutableState.update { it.copy(done = done) } }
        val location = core.locations().firstOrNull { it.id == move.location }
        if (location != null && location.path != move.to) {
            try {
                withContext(files) {
                    val size = carrier.size()
                    mutableState.update { it.copy(total = size) }
                    val room = generateSequence(to) { it.parentFile }.first { it.exists() }.usableSpace
                    if (!to.exists() && size + SPARE > room) throw NoRoom()
                    carrier.copy()
                }
                // Again: a person can have turned one on meanwhile.
                rest(move)
                core.updateLocationBookmark(move.location, null, move.to)
            } catch (error: Exception) {
                // It stays where it was, and what was copied goes again.
                withContext(files) { runCatching { carrier.undo() } }
                wake(move, runs = false)
                throw error
            }
            quietly { core.renameLocation(move.location, nameAfter(location.name, move.way)) }
        }
        withContext(files) { if (location == null) carrier.undo() else carrier.settle() }
        wake(move, runs = location != null)
    }

    /** No sync of the folder starts while it is between two places, and one that runs is stopped first. */
    private suspend fun rest(move: FolderMove) {
        for (sync in using(move)) if (sync.sync.settings.enabled) core.setSyncEnabled(sync.sync.id, false)
        val ids = using(move).map { it.sync.id }
        for (run in core.runningSyncs().filter { it.syncId() in ids && !it.isFinished() }) {
            run.cancel()
            quietly { run.wait() }
        }
    }

    private suspend fun using(move: FolderMove): List<SyncOverview> = core.syncs().filter { move.location in it.ends }

    /** On again, those that were; and run now: what was stopped for the move goes on. */
    private suspend fun wake(
        move: FolderMove,
        runs: Boolean,
    ) {
        for (id in move.syncs) quietly { core.setSyncEnabled(id, true) }
        core.setSettingText(JOURNAL, "")
        if (runs) for (id in move.syncs) quietly { core.startSync(id, RunTrigger.MANUAL) }
    }

    /** "Photos (Hidden from Other Apps)" and "Photos". */
    private fun nameAfter(
        name: String,
        way: FolderWay,
    ): String {
        val (before, after) = storage.hiddenName(MARK).split(MARK, limit = 2).let { it.first() to it.last() }
        val plain = name.removeSurrounding(before, after).ifBlank { name }
        return if (way == FolderWay.SHOW) plain else storage.hiddenName(plain)
    }

    private suspend fun read(): FolderMove? =
        core.settingText(JOURNAL)?.takeIf { it.isNotEmpty() }?.let { text ->
            runCatching { Json.decodeFromString<FolderMove>(text) }.getOrNull()
        }

    private suspend fun write(move: FolderMove) = core.setSettingText(JOURNAL, Json.encodeToString(move))

    private class NoRoom : Exception()

    private companion object {
        const val JOURNAL = "app.folder-move"
        const val MARK = "\u0001"
        const val ID = 8
        const val SPARE = 50_000_000L
    }
}

/** What is written down before the first file is touched. */
@Serializable
internal data class FolderMove(
    val id: String,
    val location: Long,
    val way: FolderWay,
    val from: String,
    val to: String,
    /** The syncs that were on, and are again afterwards. */
    val syncs: List<Long>,
)
