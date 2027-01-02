package com.roadwaffle.ferry.ui.syncs

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Places
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.SyncWarning
import uniffi.ferry_ffi.newSyncDraft

/** One of the two folders of a sync that is being made. */
sealed interface SyncFolder {
    /** A folder that is there: a location, or one inside it. */
    data class Existing(
        val locationId: Long,
        val path: String,
    ) : SyncFolder

    /** A folder Ferry makes on this phone when the sync starts, named after the sync. */
    data class New(
        val hidden: Boolean,
    ) : SyncFolder
}

data class NewSyncState(
    val first: SyncFolder? = null,
    val other: SyncFolder? = null,
    /** Beside the other one: each is a pair of its own with the first. */
    val more: List<SyncFolder.Existing> = emptyList(),
    /** Typed; without it the sync is named after its folders. */
    val name: String? = null,
    /** Everything that is not asked first, as the defaults have it until it is changed. */
    val options: SyncDraft = NewSyncModel.draft("", 0, emptyList(), SyncMode.TWO_WAY),
    val mode: SyncMode = SyncMode.TWO_WAY,
    val triggers: List<SyncTrigger> = NewSyncModel.usualTriggers,
    /** Folders inside the first one that are left out from the start. */
    val skipped: Set<String> = emptySet(),
    val starting: Boolean = false,
    /** Other syncs that share a folder with this one, said before it starts. */
    val shared: List<SyncWarning> = emptyList(),
    val problem: Problem? = null,
)

/** A new sync in three taps: a folder, another, and Start Syncing (SPEC §16.3). */
class NewSyncModel(
    private val core: CoreInterface,
    private val places: Places,
    start: SyncFolder?,
    mode: SyncMode = SyncMode.TWO_WAY,
    private val joined: (String, String) -> String,
) : ViewModel() {
    private val mutableState = MutableStateFlow(NewSyncState(first = start, mode = mode))
    val state: StateFlow<NewSyncState> = mutableState.asStateFlow()

    fun setFirst(folder: SyncFolder?) =
        mutableState.update {
            it.copy(
                first = folder,
                skipped = emptySet(),
                other =
                    it.other.takeIf { other ->
                        other != folder
                    },
                problem = null,
            )
        }

    fun setOther(folder: SyncFolder?) = mutableState.update { it.copy(other = folder, problem = null) }

    fun addMore(folder: SyncFolder.Existing) =
        mutableState.update {
            if (folder in it.more || folder == it.first || folder == it.other) it else it.copy(more = it.more + folder)
        }

    fun removeMore(folder: SyncFolder.Existing) = mutableState.update { it.copy(more = it.more - folder) }

    fun setName(name: String) = mutableState.update { it.copy(name = name) }

    fun setOptions(change: (SyncDraft) -> SyncDraft) = mutableState.update { it.copy(options = change(it.options)) }

    fun forgetShared() = mutableState.update { it.copy(shared = emptyList()) }

    /** What the sync will be called. */
    fun name(places: PlacesState): String {
        val now = state.value
        val first = now.first ?: return now.name.orEmpty()
        return now.name ?: now.other?.let { suggestedName(first, it, places, joined) }.orEmpty()
    }

    fun setMode(mode: SyncMode) = mutableState.update { it.copy(mode = mode) }

    /** Switching a folder off takes what was switched off inside it along. */
    fun setSkipped(
        path: String,
        skip: Boolean,
    ) = mutableState.update { state ->
        val others = state.skipped.filterNot { it == path || it.startsWith("$path/") }.toSet()
        state.copy(skipped = if (skip) others + path else others)
    }

    fun setTriggers(triggers: List<SyncTrigger>) = mutableState.update { it.copy(triggers = triggers) }

    fun start(
        onStarted: (Long) -> Unit,
        /** The person has read which other syncs share a folder. */
        knowing: Boolean = false,
    ) {
        val now = state.value
        val first = now.first ?: return
        val other = now.other ?: return
        if (now.starting) return
        // Nothing offers it; this is the last look, since such a sync could lose files (SPEC §7).
        val chosen = (listOf(first, other) + now.more).filterIsInstance<SyncFolder.Existing>()
        if (chosen.any { places.state.value.isOnCard(it.locationId) }) {
            mutableState.update { it.copy(problem = onCard) }
            return
        }
        mutableState.update { it.copy(starting = true, problem = null, shared = emptyList()) }
        viewModelScope.launch {
            try {
                val name = name(places.state.value)
                val all = listOf(first, other) + now.more
                if (!knowing) {
                    // Asked before a folder is made: one that is not there yet is in no other sync.
                    val there = all.filterIsInstance<SyncFolder.Existing>().associateWith { place(it, name) }
                    val hub = there[first]
                    val others = (all - first).mapNotNull { there[it] }
                    val shared =
                        if (hub == null || others.isEmpty()) emptyList() else core.checkSyncFolders(hub, others, null)
                    if (shared.isNotEmpty()) {
                        mutableState.update { it.copy(shared = shared) }
                        return@launch
                    }
                }
                val firstId = place(first, name)
                val others = (listOf(other) + now.more).map { place(it, name) }
                val draft =
                    now.options.copy(
                        name = name,
                        hubLocationId = firstId,
                        targetLocationIds = others,
                        mode = now.mode,
                        triggers = now.triggers,
                    )
                val made =
                    if (now.skipped.isEmpty()) {
                        core.addSync(draft)
                    } else {
                        core.addSyncSkipping(draft, now.skipped.sorted()).created
                    }
                onStarted(made.sync.sync.id)
            } catch (stopped: CancellationException) {
                throw stopped
            } catch (error: Exception) {
                mutableState.update { it.copy(problem = error.problem()) }
            } finally {
                mutableState.update { it.copy(starting = false) }
            }
        }
    }

    private suspend fun place(
        folder: SyncFolder,
        name: String,
    ): Long =
        when (folder) {
            is SyncFolder.Existing -> {
                if (folder.path.isEmpty()) {
                    folder.locationId
                } else {
                    core.addSyncFolder(folder.locationId, folder.path, createFolder = false).id
                }
            }

            is SyncFolder.New -> {
                (if (folder.hidden) places.newHiddenFolder(name) else places.newVisibleFolder(name)).id
            }
        }

    companion object {
        private const val CHANGE_DELAY_SECS = 5u

        val onChange = SyncTrigger.OnChange(CHANGE_DELAY_SECS)
        val usualTriggers = listOf(SyncTrigger.Manual, SyncTrigger.OnOpen, onChange)

        /** The defaults a person never has to see (SPEC §5): the core's, with when it runs. */
        fun draft(
            name: String,
            first: Long,
            others: List<Long>,
            mode: SyncMode,
            triggers: List<SyncTrigger> = usualTriggers,
        ): SyncDraft =
            newSyncDraft(name, first, others, mode).copy(
                triggers = triggers,
                reviewFirstRun = false,
            )

        /** "Photos" when both folders are called that, "Photos and NAS" otherwise. A folder Ferry makes does not name it. */
        fun suggestedName(
            first: SyncFolder,
            other: SyncFolder,
            places: PlacesState,
            joined: (String, String) -> String,
        ): String {
            fun short(folder: SyncFolder): String? =
                (folder as? SyncFolder.Existing)?.let {
                    if (it.path.isEmpty()) places.name(it.locationId) else lastName(it.path)
                }
            val one = short(first)
            val two = short(other)
            return when {
                one == null -> two ?: Places.OWN_FOLDER
                two == null || one.equals(two, ignoreCase = true) -> one
                else -> joined(one, two)
            }
        }
    }
}

private val onCard = Problem(R.string.card_no_sync, R.string.card_no_sync_advice, "app.sync.on-card")
