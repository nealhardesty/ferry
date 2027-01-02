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
    /** The location of a move that began and did not end: its syncs are off until it does. */
    val unfinished: Long? = null,
)

/**
 * Takes a sync's folder from where only Ferry sees it to the folder Ferry in the phone's storage, or back
 * (SPEC §19.6). The two are different storages on Android, so the files are copied, read back, and only then removed
 * from where they were. What is going on is written down first: when it is cut off, the next start goes on with it.
 *
 * The location keeps its number, and so its syncs keep their history and what they leave out. Nothing tells the core
 * that the folder is another one (most have no ID on Android, SPEC §6.19), so a file missing from the new place would be
 * taken for deleted: the place is switched only when every file is there, with its time. Until the move is over no
 * sync of the folder can be started or turned on ([Syncs.hold]).
 */
class FolderMoves(
    private val core: CoreInterface,
    private val places: Places,
    private val syncs: Syncs,
    private val storage: DeviceStorage,
    private val folders: AppFolders,
    private val scope: CoroutineScope,
    private val files: CoroutineDispatcher = Dispatchers.IO,
) {
    private val mutableState = MutableStateFlow(FolderMovesState())
    val state: StateFlow<FolderMovesState> = mutableState.asStateFlow()
    private val one = Mutex()

    /** Called before each file, for tests: the folder as others write to it. */
    internal var onFile: (File) -> Unit = {}
    private val shown get() = File(storage.root, Places.OWN_FOLDER)

    /** Goes on with one that was cut off, as soon as Ferry may use the phone's storage. */
    fun begin() {
        scope.launch {
            // Also while Ferry may not use the storage: its syncs wait, and it is said why.
            quietly { one.withLock { read()?.let(::stuck) } }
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
        // One at a time: what is written down is about one.
        if (state.value.moving != null || state.value.unfinished != null) return
        mutableState.value = FolderMovesState(moving = location.id)
        scope.launch { one.withLock { tell(location.id, way) { start(location, way) } } }
    }

    fun seen() = mutableState.update { it.copy(arrived = null, problem = null, failed = null) }

    /** Try Again, for a move that began and did not end. */
    fun again() {
        if (state.value.moving != null) return
        scope.launch { resume() }
    }

    internal suspend fun resume() =
        one.withLock {
            val move = read() ?: return@withLock
            // Without the permission the old folder looks like one that is gone.
            if (!storage.isAllowed()) {
                mutableState.update {
                    it.copy(
                        problem = Problem(R.string.home_allow_title, R.string.home_allow_body, "permission"),
                        failed = move.location,
                    )
                }
                return@withLock stuck(move)
            }
            mutableState.value = FolderMovesState(moving = move.location)
            syncs.hold(Moving(move.location))
            tell(move.location, move.way) { carry(move) }
        }

    private fun stuck(move: FolderMove) {
        mutableState.update { it.copy(moving = null, unfinished = move.location) }
        syncs.hold(Moving(move.location, isStuck = true))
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
            } catch (refusal: MoveRefusal) {
                refusal.problem()
            } catch (error: IOException) {
                Problem(R.string.move_failed, R.string.move_failed_advice, CODE)
            } catch (error: Exception) {
                if (error is kotlinx.coroutines.CancellationException) throw error
                error.problem()
            }
        // Begun and not over: whatever it was, the same is said of where the files are, and it can go on.
        val left = read()
        val said =
            if (left ==
                null
            ) {
                problem
            } else {
                problem?.copy(advice = R.string.move_unfinished, retryable = true, names = emptyList())
            }
        syncs.hold(left?.let { Moving(it.location, isStuck = true) })
        mutableState.value =
            FolderMovesState(
                arrived = (id to way).takeIf { problem == null },
                problem = said,
                failed = id,
                unfinished = left?.location,
            )
        places.reload()
        syncs.reload()
    }

    private fun MoveRefusal.problem(): Problem =
        when (this) {
            is MoveRefusal.Gone -> {
                Problem(R.string.move_gone, R.string.move_gone_advice, "$CODE.gone")
            }

            is MoveRefusal.Busy -> {
                Problem(R.string.move_busy, R.string.move_busy_advice, "$CODE.busy")
            }

            is MoveRefusal.NoRoom -> {
                Problem(R.string.move_no_room, R.string.move_no_room_advice, "$CODE.full")
            }

            is MoveRefusal.Clash -> {
                Problem(R.string.move_clash, R.string.move_clash_advice, "$CODE.names", names = listOf(one, two))
            }

            is MoveRefusal.Name -> {
                Problem(R.string.move_name, R.string.move_name_advice, "$CODE.name", names = listOf(name))
            }
        }

    private suspend fun start(
        location: LocationRecord,
        way: FolderWay,
    ) {
        if (read() != null) return
        syncs.hold(Moving(location.id))
        if (way == FolderWay.SHOW) places.phone()
        val parent = if (way == FolderWay.SHOW) shown else folders.hidden
        val from = File(location.path)
        val taken = core.locations().map { it.path }.toSet()
        val name = FolderNames.free(from.name) { File(parent, it).let { at -> at.exists() || at.path in taken } }
        val using = core.syncs().filter { location.id in it.ends }
        carry(
            FolderMove(
                id = UUID.randomUUID().toString().take(ID),
                location = location.id,
                way = way,
                from = from.path,
                to = File(parent, name).path,
                syncs = using.filter { it.sync.settings.enabled }.map { it.sync.id },
            ).also { write(it) },
        )
    }

    /** From wherever it was cut off: each part finds done what is done. */
    private suspend fun carry(begun: FolderMove) {
        var move = rest(begun)
        val from = File(move.from)
        val to = File(move.to)
        val kept = File(folders.support, "folder-move-${move.id}.txt")
        withContext(files) { MoveLedger(kept) }.use { ledger ->
            val carrier = FolderCarrier(from, to, move.id, ledger, isParticular = move.way == FolderWay.SHOW)
            carrier.onFile = onFile
            carrier.onDone = { done -> mutableState.update { it.copy(done = maxOf(done, it.done)) } }
            val location = core.locations().firstOrNull { it.id == move.location }
            if (location?.path == move.from) {
                try {
                    withContext(files) { bring(carrier, to) }
                    // Again: a sync can have been turned on meanwhile, and what its run did is brought as well.
                    move = rest(move)
                    withContext(files) {
                        carrier.copy()
                        carrier.check()
                    }
                    core.updateLocationBookmark(move.location, null, move.to)
                } catch (error: Exception) {
                    // It stays where it was, and what was copied goes again.
                    val stays = withContext(files) { runCatching { carrier.undo() }.getOrDefault(false) }
                    if (stays && error is MoveRefusal.Gone) quietly { places.keepHidden(to) }
                    wake(move, runs = false)
                    kept.delete()
                    throw error
                }
                quietly { core.renameLocation(move.location, nameAfter(location.name, move.way)) }
            }
            // A location that was taken out of Ferry meanwhile: its folder stays where most of it is.
            val isThere = location != null || ledger.isSettling
            withContext(files) { if (isThere) carrier.settle() else carrier.undo() }
            wake(move, runs = location != null)
        }
        withContext(files) { kept.delete() }
    }

    @SuppressLint("UsableSpace") // What Android could free by clearing caches is not counted on.
    private fun bring(
        carrier: FolderCarrier,
        to: File,
    ) {
        carrier.check()
        val size = carrier.size()
        mutableState.update { it.copy(total = size) }
        val room = generateSequence(to) { it.parentFile }.first { it.exists() }.usableSpace
        if (!to.exists() && size + SPARE > room) throw MoveRefusal.NoRoom()
        carrier.copy()
    }

    /**
     * No sync of the folder starts while it is between two places, and one that runs is stopped first. Returns the
     * move with those that were on, which is written down before they are off.
     */
    private suspend fun rest(move: FolderMove): FolderMove {
        val all = using(move)
        val on = all.filter { it.sync.settings.enabled }.map { it.sync.id }
        val known = move.copy(syncs = (move.syncs + on).distinct())
        if (known != move) write(known)
        for (id in on) core.setSyncEnabled(id, false)
        val ids = all.map { it.sync.id }
        for (run in core.runningSyncs().filter { it.syncId() in ids && !it.isFinished() }) {
            run.cancel()
            quietly { run.wait() }
        }
        return known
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

    private companion object {
        const val JOURNAL = "app.folder-move"
        const val CODE = "app.folder-move"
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
