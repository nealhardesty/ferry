package com.roadwaffle.ferry.runtime

import android.content.SharedPreferences
import androidx.core.content.edit
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ClashChoice
import uniffi.ferry_ffi.ClashPolicy
import uniffi.ferry_ffi.ClashQuestion
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.MobileDataQuestion
import uniffi.ferry_ffi.TransferKind
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferReport
import uniffi.ferry_ffi.TransferState
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/** Something in a location, to be copied, moved, deleted or shared. */
data class Selection(
    val locationId: Long,
    val paths: List<String>,
)

data class TransfersState(
    /** Newest first. */
    val jobs: List<TransferRecord> = emptyList(),
) {
    val active: List<TransferRecord> = jobs.filter { it.isActive }

    /** Everything that is not over, what is paused too. */
    val open: List<TransferRecord> = jobs.filterNot { it.isOver }
    val over: List<TransferRecord> = jobs.filter { it.isOver }

    /** The names that are taken and stop a job, the oldest first. */
    val questions: List<ClashQuestion> = active.mapNotNull { it.question }.reversed()
    val question: ClashQuestion? = questions.firstOrNull()

    /** The oldest large one that waits to be told that it may use mobile data (SPEC §9.7). */
    val mobileData: MobileDataQuestion? = active.mapNotNull { it.mobileData }.lastOrNull()

    val failed: Int = jobs.count { it.state == TransferState.FAILED }

    /** Whether there is a reason to look at the list: something is not over, or went wrong. */
    val isWorthALook: Boolean = open.isNotEmpty() || failed > 0

    /** What could not be done and ended after [seen], the last time somebody looked. */
    fun failedSince(seen: Long): List<TransferRecord> =
        jobs.filter { it.state == TransferState.FAILED && (it.finishedMs ?: 0) > seen }
}

val TransferRecord.isActive: Boolean get() = state == TransferState.QUEUED || state == TransferState.RUNNING

/** One question, whichever answer it gets: a job can have a second one about another name. */
val ClashQuestion.key: String get() = "$transferId:${incoming.path}"

/** Copies, moves and deletes, which go on while the person does something else (SPEC §9). */
class Transfers(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
    private val inbox: File,
    private val kept: SharedPreferences? = null,
) {
    private val mutableState = MutableStateFlow(TransfersState())
    val state: StateFlow<TransfersState> = mutableState.asStateFlow()

    private val mutableSeen = MutableStateFlow(kept?.getLong(SEEN, 0) ?: 0)

    /** When the newest failure ended that somebody has looked at, across launches. */
    val seen: StateFlow<Long> = mutableSeen.asStateFlow()

    /** Somebody has seen what failed until now: it is said no more, and stays in the list. */
    fun see() {
        val newest = state.value.failedSince(seen.value).maxOfOrNull { it.finishedMs ?: 0 } ?: return
        mutableSeen.value = newest
        kept?.edit { putLong(SEEN, newest) }
    }

    private val mutableProblem = MutableStateFlow<Problem?>(null)

    /** Why something a person asked of a job could not be done. It is said wherever they are. */
    val problem: StateFlow<Problem?> = mutableProblem.asStateFlow()

    fun problemSeen() {
        mutableProblem.value = null
    }

    private val mutableLater = MutableStateFlow<Set<String>>(emptySet())

    /** The questions somebody put off: they are asked again from the list, and not by themselves. */
    val later: StateFlow<Set<String>> = mutableLater.asStateFlow()

    fun putOff(question: ClashQuestion) = mutableLater.update { it + question.key }

    fun askAgain(question: ClashQuestion) = mutableLater.update { it - question.key }

    private val mutableShowing = MutableStateFlow(false)

    /**
     * Whether something has been under way long enough to be worth a line on the screen. What is over in a moment
     * is never announced, and between two jobs the line stays, so nothing flickers.
     */
    val showing: StateFlow<Boolean> = mutableShowing.asStateFlow()

    fun begin() {
        scope.launch {
            state.map { it.active.isNotEmpty() }.distinctUntilChanged().collectLatest { busy ->
                delay(SETTLES_MS)
                mutableShowing.value = busy
            }
        }
        // From now on there is somebody who can answer.
        core.askBeforeLargeTransfers()
        // Looked at before anything can be shared: what comes in from now on is wanted.
        Inbox.restore(inbox)
        val left = inbox.listFiles().orEmpty()
        scope.launch {
            events.collect { event ->
                when (event) {
                    is Event.TransferChanged -> put(event.transfer)

                    is Event.TransferProgress -> progress(event.progress)

                    is Event.TransferNeedsAnswer -> quietly { put(core.transfer(event.question.transferId)) }

                    // The finished jobs of a vault leave the list with its keys (SPEC §10.5).
                    is Event.Missed, is Event.VaultLocked -> reload()

                    else -> Unit
                }
            }
        }
        scope.launch {
            reload()
            // What came from another app stays while it waits for a place (Inbox), or for a job that can go on.
            val wanted =
                state.value.jobs
                    .filter { it.canResume }
                    .flatMap { broughtBy(it) }
            left.filterNot { Inbox.isWaiting(it) || it in wanted }.forEach { it.deleteRecursively() }
        }
    }

    suspend fun reload() =
        quietly {
            val jobs = core.transfers(null, SHOWN).transfers
            mutableState.update { TransfersState(jobs) }
        }

    private fun put(job: TransferRecord) {
        mutableState.update { state ->
            val known = state.jobs.any { it.id == job.id }
            TransfersState(
                if (known) {
                    state.jobs.map {
                        if (it.id == job.id) job else it
                    }
                } else {
                    listOf(job) + state.jobs
                },
            )
        }
        if (job.isOver && !job.canResume) letGo(job)
    }

    /** What each job brings in, by its number: a job into a vault keeps no names to find it by (SPEC §10.5). */
    private val brought = ConcurrentHashMap<Long, File>()

    /** Ferry's own folders with what a job brings in from another app. */
    private fun broughtBy(job: TransferRecord): Set<File> =
        job.sourcePaths
            .takeIf { job.kind == TransferKind.UPLOAD }
            .orEmpty()
            .map(::File)
            .filter { it.startsWith(inbox) }
            .mapNotNull { it.parentFile }
            .plus(listOfNotNull(brought[job.id]))
            .toSet()

    /** Whether the only copy Ferry has of something another app gave it goes with this job. */
    fun holdsFiles(job: TransferRecord): Boolean = job.canResume && broughtBy(job).any { it.exists() }

    private fun letGo(job: TransferRecord) {
        broughtBy(job).forEach { it.deleteRecursively() }
        brought -= job.id
    }

    private fun progress(now: uniffi.ferry_ffi.TransferProgress) =
        mutableState.update { state ->
            TransfersState(
                state.jobs.map {
                    if (it.id != now.transferId) {
                        it
                    } else {
                        it.copy(
                            phase = now.phase,
                            bytesDone = now.bytesDone,
                            bytesTotal = now.bytesTotal,
                            filesDone = now.filesDone,
                            filesTotal = now.filesTotal,
                            current = now.current,
                        )
                    }
                },
            )
        }

    fun copy(
        from: Selection,
        to: Long,
        folder: String,
    ) = put(core.queueCopy(from.locationId, from.paths, to, folder, ClashPolicy.ASK))

    fun move(
        from: Selection,
        to: Long,
        folder: String,
    ) = put(core.queueMove(from.locationId, from.paths, to, folder, ClashPolicy.ASK))

    /** It may use mobile data. When Wi-Fi came back a moment ago it goes on by itself, and nothing is asked any more. */
    fun useMobileData(question: MobileDataQuestion) {
        scope.launch {
            val failed = runCatching { core.useMobileData(question.transferId) }.exceptionOrNull()
            quietly { put(core.transfer(question.transferId)) }
            if (failed != null && state.value.active.any { it.mobileData?.transferId == question.transferId }) {
                mutableProblem.value = failed.problem()
            }
        }
    }

    /** Whether it was begun. Why not is said like any other failure of a job. */
    fun delete(what: Selection): Boolean = trying { put(core.queueDelete(what.locationId, what.paths)) }

    /** A copy beside it, under a numbered name. */
    fun duplicate(
        locationId: Long,
        path: String,
    ) = put(core.queueDuplicate(locationId, path))

    /** Makes a zip beside what is packed. */
    suspend fun compress(what: Selection) = put(core.queueCompress(what.locationId, what.paths, null))

    /** Unpacks a zip into a new folder beside it. */
    suspend fun extract(archive: ItemPlace) = put(core.queueExtract(archive, emptyList(), null, ClashPolicy.ASK))

    /** Files another app gave Ferry, already copied into one folder of [inbox]. */
    fun bringIn(
        files: List<File>,
        to: Long,
        folder: String,
    ) {
        if (files.isEmpty()) return
        val job = core.queueImport(files.map { it.path }, to, folder, ClashPolicy.ASK)
        files
            .first()
            .parentFile
            ?.takeIf { it.startsWith(inbox) }
            ?.let { brought[job.id] = it }
        put(job)
    }

    fun answer(
        question: ClashQuestion,
        choice: ClashChoice,
        forAll: Boolean,
    ) = trying { core.answerClash(question.transferId, choice, forAll) }

    fun stop(id: Long) = trying { put(core.cancelTransfer(id)) }

    fun pause(id: Long) = trying { put(core.pauseTransfer(id)) }

    /** What was paused since its card went. */
    private val waiting = mutableSetOf<Long>()

    /**
     * Pauses what reads or writes places that went, and goes on with it once they are back. Android ends every app
     * that keeps a file of a card open which is being taken out ([CardSignal]), with all else that app is doing.
     */
    fun away(places: Set<Long>) {
        fun TransferRecord.isHeld() = sourceLocationId in places || destLocationId in places
        val jobs = state.value.jobs
        jobs.filter { it.isActive && it.isHeld() }.forEach { job ->
            quietly {
                put(core.pauseTransfer(job.id))
                waiting += job.id
            }
        }
        val back = jobs.filter { it.id in waiting && !it.isActive && !it.isHeld() }
        waiting -= back.map { it.id }.toSet()
        back.filterNot { it.isOver }.forEach { quietly { put(core.resumeTransfer(it.id)) } }
    }

    fun goOn(id: Long) = trying { put(core.resumeTransfer(id)) }

    fun clear() {
        val over = state.value.over
        if (trying { core.clearFinishedTransfers() }) over.forEach(::letGo)
        scope.launch { reload() }
    }

    /** Takes one that is over out of the list. What it did stays done. */
    fun remove(job: TransferRecord) =
        trying {
            core.removeTransfer(job.id)
            letGo(job)
            mutableState.update { state -> TransfersState(state.jobs.filterNot { it.id == job.id }) }
        }

    /** What a job did, item by item; `null` once Ferry was closed since. */
    fun report(id: Long): TransferReport? = core.transferReport(id)

    private fun trying(work: () -> Unit): Boolean =
        try {
            work()
            true
        } catch (error: Exception) {
            if (!error.isCancelled()) mutableProblem.value = error.problem()
            false
        }

    private companion object {
        const val SHOWN = 100u
        const val SEEN = "seen"
        const val SETTLES_MS = 700L
    }
}

/** Whether nothing more will come of it. */
val TransferRecord.isOver: Boolean
    get() = state == TransferState.DONE || state == TransferState.FAILED || state == TransferState.CANCELLED
