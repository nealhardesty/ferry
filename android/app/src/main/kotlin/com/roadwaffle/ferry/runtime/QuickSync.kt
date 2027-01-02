package com.roadwaffle.ferry.runtime

import android.content.SharedPreferences
import androidx.core.content.edit
import com.roadwaffle.ferry.ui.syncs.NewSyncModel
import com.roadwaffle.ferry.words.MOVING
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultStatus

/** A place that one-tap syncs go to, and the folder in it that theirs are made in. */
data class QuickPlace(
    val locationId: Long,
    val folder: String = "",
) {
    /** As it is kept between launches. */
    val text: String get() = "$locationId:$folder"

    companion object {
        fun of(text: String?): QuickPlace? {
            val (id, folder) = text?.split(':', limit = 2)?.takeIf { it.size == 2 } ?: return null
            return id.toLongOrNull()?.let { QuickPlace(it, folder) }
        }
    }
}

/** What the menu of a folder offers (SPEC §16.2, "One tap"). */
sealed interface QuickOffer {
    /** A sync carries it. [partOf]: it is inside a side, and not the side itself. */
    data class SyncNow(
        val sync: SyncOverview,
        val partOf: Boolean,
    ) : QuickOffer

    data class Stop(
        val sync: SyncOverview,
    ) : QuickOffer

    /** One tap makes a sync with [path] there. */
    data class To(
        val place: QuickPlace,
        val path: String,
        val label: String,
    ) : QuickOffer

    /** Where to is not known, or needs a look: New Sync asks. */
    data object Choose : QuickOffer

    data class Locked(
        val vault: VaultStatus,
    ) : QuickOffer

    data object FerrysOwn : QuickOffer

    /** On a card or a drive, which Ferry does not sync. */
    data object OnCard : QuickOffer

    data class HoldsASync(
        val name: String,
    ) : QuickOffer
}

/** The rules of one tap, apart from any screen. */
object QuickSync {
    private const val TRASH = ".sync-trash"

    /** [own] is the folder of Ferry's that syncs bring files down to; [to] is where this person's syncs go. */
    fun offer(
        syncs: SyncsState,
        places: PlacesState,
        locationId: Long,
        path: String,
        own: QuickPlace?,
        to: QuickPlace?,
    ): QuickOffer {
        val here = tidy(path)
        val location = places.location(locationId) ?: return QuickOffer.Choose
        if (places.isOnCard(locationId)) return QuickOffer.OnCard
        locked(places, locationId)?.let { return QuickOffer.Locked(it) }
        if (TRASH in here.split('/')) return QuickOffer.FerrysOwn

        val carried = syncs.carrying(places, locationId, here)
        (carried.firstOrNull { it.path.isEmpty() } ?: carried.firstOrNull())?.let { by ->
            val runs = by.sync.running || by.sync.sync.id in syncs.live
            return if (runs) QuickOffer.Stop(by.sync) else QuickOffer.SyncNow(by.sync, partOf = by.path.isNotEmpty())
        }
        // A side of a sync is somewhere below it, and the two would overlap (SPEC §6.12).
        holder(syncs, places, locationId, here)?.let { return QuickOffer.HoldsASync(it.sync.settings.name) }

        // From a server to this phone; from this phone to where this person's syncs go. What is in a vault is sent
        // nowhere by one tap: where its files can be read is a thing to choose.
        val goes =
            when (location.kind) {
                LocationKind.REMOTE -> own
                LocationKind.VAULT -> null
                else -> to
            } ?: return QuickOffer.Choose
        val place = places.listed.firstOrNull { it.id == goes.locationId } ?: return QuickOffer.Choose
        val target = join(goes.folder, folderName(places, location, here))
        val asks =
            locked(places, place.id) != null ||
                (places.isShareTop(place) && tidy(goes.folder).isEmpty()) ||
                (place.id == locationId && overlap(target, here)) ||
                syncs.carrying(places, place.id, target).isNotEmpty() ||
                holder(syncs, places, place.id, target) != null
        return if (asks) QuickOffer.Choose else QuickOffer.To(goes, target, label(places, goes))
    }

    /** What the new folder is called, and the sync: as the folder, or as the place when it is all of one. */
    fun folderName(
        places: PlacesState,
        location: LocationRecord,
        path: String,
    ): String = FolderNames.safe(tidy(path).ifEmpty { null }?.let(::lastName) ?: places.name(location.id))

    /** "NAS", or "NAS › Backups". */
    fun label(
        places: PlacesState,
        to: QuickPlace,
    ): String {
        val folder = tidy(to.folder)
        val name = places.name(to.locationId)
        return if (folder.isEmpty()) name else "$name › $folder"
    }

    /** Where the next one goes after a sync with this second folder: beside it. */
    fun after(
        places: PlacesState,
        otherId: Long,
        isHiddenFromOthers: (LocationRecord) -> Boolean,
    ): QuickPlace? {
        val other = places.location(otherId) ?: return null
        if (isHiddenFromOthers(other)) return null
        val placeId = if (other.hidden) other.parentLocationId ?: return null else other.id
        val place = places.listed.firstOrNull { it.id == placeId && it.kind != LocationKind.VAULT } ?: return null
        return QuickPlace(place.id, tidy(other.folder).substringBeforeLast('/', ""))
    }

    private fun locked(
        places: PlacesState,
        locationId: Long,
    ) = places.vaults.firstOrNull { !it.unlocked && it.vault.locationId == locationId }

    /** A sync with a side strictly inside a folder. */
    private fun holder(
        syncs: SyncsState,
        places: PlacesState,
        locationId: Long,
        path: String,
    ): SyncOverview? =
        syncs.syncs.firstOrNull { sync ->
            (listOf(sync.sync.settings.hubLocationId) + sync.targets.map { it.locationId }).any { id ->
                val side = places.location(id)
                side != null && side.hidden && side.parentLocationId == locationId && side.folder.isNotEmpty() &&
                    (path.isEmpty() || side.folder.startsWith("$path/"))
            }
        }

    private fun overlap(
        one: String,
        other: String,
    ) = one == other || one.isEmpty() || other.isEmpty() || one.startsWith("$other/") || other.startsWith("$one/")

    private fun tidy(path: String) = path.split('/').filter { it.isNotEmpty() }.joinToString("/")

    private fun join(
        folder: String,
        name: String,
    ) = listOf(tidy(folder), name).filter { it.isNotEmpty() }.joinToString("/")
}

/** What Ferry says quietly at the foot of the screen, and takes away again. */
sealed interface QuickNotice {
    /** One tap made a sync: [label] is where the folder goes. Options and Cancel are offered with it. */
    data class Made(
        val syncId: Long,
        val name: String,
        val label: String,
    ) : QuickNotice

    /** The sync was taken back. */
    data object Removed : QuickNotice
}

data class QuickState(
    /** Chosen in Settings. `null`: wherever the last sync went. */
    val chosen: QuickPlace? = null,
    val last: QuickPlace? = null,
    val notice: QuickNotice? = null,
    val problem: Problem? = null,
)

/** One-tap syncs: where they go, how one is made, and how it is taken back. */
class QuickSyncs(
    private val core: CoreInterface,
    private val places: Places,
    private val syncs: Syncs,
    private val scope: CoroutineScope,
    private val kept: SharedPreferences?,
    /** Goes on with a folder's move that stopped on the way. */
    private val onMoveAgain: () -> Unit = {},
    /** Shows the question of a run that stopped to ask. */
    private val onAsks: (Long) -> Unit,
) {
    private val mutableState =
        MutableStateFlow(
            QuickState(QuickPlace.of(kept?.getString(CHOSEN, null)), QuickPlace.of(kept?.getString(LAST, null))),
        )
    val state: StateFlow<QuickState> = mutableState.asStateFlow()

    fun choose(place: QuickPlace?) {
        mutableState.update { it.copy(chosen = place) }
        kept?.edit { putString(CHOSEN, place?.text) }
    }

    private fun remember(place: QuickPlace?) {
        if (place == null) return
        mutableState.update { it.copy(last = place) }
        kept?.edit { putString(LAST, place.text) }
    }

    fun offer(
        syncs: SyncsState,
        places: PlacesState,
        now: QuickState,
        locationId: Long,
        path: String,
    ): QuickOffer =
        QuickSync.offer(syncs, places, locationId, path, this.places.ownFolder(places), now.chosen ?: now.last)

    /** New Sync made one: the next goes to the same place. */
    fun made(syncId: Long) {
        scope.launch {
            quietly {
                places.reload()
                val other =
                    core
                        .syncs()
                        .firstOrNull { it.sync.id == syncId }
                        ?.targets
                        ?.firstOrNull()
                        ?.locationId
                if (other != null) remember(QuickSync.after(places.state.value, other, places::isHiddenFromOthers))
            }
        }
    }

    /** Runs a sync from where the person is. Only a run that stops to ask takes them to its question. */
    fun run(syncId: Long) =
        syncs.run(syncId) { ended ->
            if (!ended.needsApproval) return@run
            mutableState.update { now ->
                if ((now.notice as? QuickNotice.Made)?.syncId == syncId) now.copy(notice = null) else now
            }
            onAsks(syncId)
        }

    fun review(syncId: Long) = onAsks(syncId)

    /** Does what the main button of a sync said when it was pressed. [onUnlock] asks for the vault it waits for. */
    fun act(
        syncId: Long,
        start: SyncStart,
        onUnlock: (VaultStatus) -> Unit,
    ) {
        when (start) {
            SyncStart.Stop -> {
                syncs.stop(syncId)
            }

            SyncStart.Review -> {
                review(syncId)
            }

            SyncStart.Run -> {
                run(syncId)
            }

            is SyncStart.Unlock -> {
                onUnlock(start.vault)
            }

            is SyncStart.Moving -> {
                if (start.isStuck) onMoveAgain() else mutableState.update { it.copy(problem = failure(MOVING)) }
            }

            SyncStart.TurnOn -> {
                scope.launch {
                    try {
                        syncs.turn(syncId, true)
                        goOn(syncId, onUnlock)
                    } catch (error: Exception) {
                        mutableState.update { it.copy(problem = error.problem()) }
                    }
                }
            }
        }
    }

    /** What was in the way is gone: a vault is open, or the sync is on. There may be another vault in the way. */
    fun goOn(
        syncId: Long,
        onUnlock: (VaultStatus) -> Unit,
    ) {
        scope.launch {
            places.reload()
            syncs.reload()
            val sync = syncs.state.value.sync(syncId) ?: return@launch
            when (val next = SyncStart.of(sync, syncs.state.value, places.state.value)) {
                is SyncStart.Unlock -> {
                    withContext(Dispatchers.Main) { onUnlock(next.vault) }
                }

                SyncStart.Review, SyncStart.Run -> {
                    act(syncId, next, onUnlock)
                }

                SyncStart.Stop, SyncStart.TurnOn, is SyncStart.Moving -> {}
            }
        }
    }

    /** A vault was opened to sync a folder of it: does what its menu offers now that it is. */
    fun carryOn(
        locationId: Long,
        path: String,
        onChoose: () -> Unit,
    ) {
        scope.launch {
            places.reload()
            syncs.reload()
            when (val now = offer(syncs.state.value, places.state.value, state.value, locationId, path)) {
                is QuickOffer.SyncNow -> {
                    run(now.sync.sync.id)
                }

                is QuickOffer.To -> {
                    make(locationId, path, now)
                }

                QuickOffer.Choose -> {
                    withContext(Dispatchers.Main) { onChoose() }
                }

                else -> {}
            }
        }
    }

    /** Makes a two-way sync of a folder with one of its name there, starts it, and says so. */
    fun make(
        locationId: Long,
        path: String,
        to: QuickOffer.To,
    ) {
        scope.launch {
            try {
                val known = places.state.value
                val here = known.location(locationId) ?: return@launch
                val name = QuickSync.folderName(known, here, path)
                val first =
                    if (path.isEmpty()) locationId else core.addSyncFolder(locationId, path, createFolder = false).id
                val other = core.addSyncFolder(to.place.locationId, to.path, createFolder = true).id
                val id =
                    core
                        .addSync(NewSyncModel.draft(name, first, listOf(other), SyncMode.TWO_WAY))
                        .sync.sync.id
                remember(to.place)
                places.reload()
                syncs.reload()
                show(QuickNotice.Made(id, name, "${to.label} › ${lastName(to.path)}"))
                run(id)
            } catch (error: Exception) {
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    /** Takes back a sync that one tap just made. What it had copied already stays where it is. */
    fun cancel(syncId: Long) {
        scope.launch {
            try {
                syncs.stop(syncId)
                // A run that is stopping holds its sync for a moment.
                repeat(STOPPING_TRIES) {
                    if (core.runningSyncs().any { it.syncId() == syncId }) delay(STOPPING_MS)
                }
                core.removeSync(syncId, emptyTrash = false)
                syncs.reload()
                show(QuickNotice.Removed)
            } catch (error: Exception) {
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    fun close() = mutableState.update { it.copy(notice = null) }

    fun problemSeen() = mutableState.update { it.copy(problem = null) }

    private fun show(notice: QuickNotice) {
        mutableState.update { it.copy(notice = notice) }
        scope.launch {
            delay(if (notice is QuickNotice.Made) MADE_MS else REMOVED_MS)
            mutableState.update { if (it.notice === notice) it.copy(notice = null) else it }
        }
    }

    private companion object {
        const val CHOSEN = "chosen"
        const val LAST = "last"
        const val MADE_MS = 8_000L
        const val REMOVED_MS = 5_000L
        const val STOPPING_MS = 50L
        const val STOPPING_TRIES = 40
    }
}
