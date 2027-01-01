package com.roadwaffle.ferry.runtime

import android.content.SharedPreferences
import androidx.core.content.edit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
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
import uniffi.ferry_ffi.TransferState
import java.io.File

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

    /** The first job that stopped at a name that is taken. */
    val question: ClashQuestion? = active.firstNotNullOfOrNull { it.question }

    /** The first large one that waits to be told that it may use mobile data (SPEC §9.7). */
    val mobileData: MobileDataQuestion? = active.firstNotNullOfOrNull { it.mobileData }

    /** What could not be done and ended after [seen], the last time somebody looked. */
    fun failedSince(seen: Long): List<TransferRecord> =
        jobs.filter { it.state == TransferState.FAILED && (it.finishedMs ?: 0) > seen }
}

val TransferRecord.isActive: Boolean get() = state == TransferState.QUEUED || state == TransferState.RUNNING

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

    fun begin() {
        // From now on there is somebody who can answer.
        core.askBeforeLargeTransfers()
        // Looked at before anything can be shared: what comes in from now on is wanted.
        val left = inbox.listFiles().orEmpty()
        scope.launch {
            events.collect { event ->
                when (event) {
                    is Event.TransferChanged -> put(event.transfer)
                    is Event.TransferProgress -> progress(event.progress)
                    is Event.TransferNeedsAnswer -> quietly { put(core.transfer(event.question.transferId)) }
                    is Event.Missed -> reload()
                    else -> Unit
                }
            }
        }
        scope.launch {
            reload()
            // What was shared to Ferry and never got anywhere, because Ferry was closed under it.
            val unfinished = mutableState.value.jobs.any { it.kind == TransferKind.UPLOAD && !it.isOver }
            if (!unfinished) left.forEach { it.deleteRecursively() }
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
        if (job.kind == TransferKind.UPLOAD && job.state == TransferState.DONE) {
            job.sourcePaths
                .map(::File)
                .filter { it.startsWith(inbox) }
                .forEach { it.parentFile?.deleteRecursively() }
        }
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
            quietly { core.useMobileData(question.transferId) }
            quietly { put(core.transfer(question.transferId)) }
        }
    }

    fun delete(what: Selection) = put(core.queueDelete(what.locationId, what.paths))

    /** A copy beside it, under a numbered name. */
    fun duplicate(
        locationId: Long,
        path: String,
    ) = put(core.queueDuplicate(locationId, path))

    /** Makes a zip beside what is packed. */
    suspend fun compress(what: Selection) = put(core.queueCompress(what.locationId, what.paths, null))

    /** Unpacks a zip into a new folder beside it. */
    suspend fun extract(archive: ItemPlace) = put(core.queueExtract(archive, emptyList(), null, ClashPolicy.ASK))

    /** Files another app gave Ferry, already copied into [inbox]. */
    fun bringIn(
        files: List<File>,
        to: Long,
        folder: String,
    ) = put(core.queueImport(files.map { it.path }, to, folder, ClashPolicy.ASK))

    fun answer(
        question: ClashQuestion,
        choice: ClashChoice,
        forAll: Boolean,
    ) = quietly { core.answerClash(question.transferId, choice, forAll) }

    fun stop(id: Long) = quietly { put(core.cancelTransfer(id)) }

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
        back.filterNot { it.isOver }.forEach { goOn(it.id) }
    }

    fun goOn(id: Long) = quietly { put(core.resumeTransfer(id)) }

    fun clear() {
        quietly { core.clearFinishedTransfers() }
        scope.launch { reload() }
    }

    private companion object {
        const val SHOWN = 100u
        const val SEEN = "seen"
    }
}

/** Whether nothing more will come of it. */
val TransferRecord.isOver: Boolean
    get() = state == TransferState.DONE || state == TransferState.FAILED || state == TransferState.CANCELLED
