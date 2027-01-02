package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.words.SyncStatus
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultStatus

/**
 * What the one main button of a sync does, as the sync stands. What is offered is done: a sync that is off is turned
 * on first, and one behind a locked vault asks for the vault and then goes on.
 */
sealed interface SyncStart {
    data object Stop : SyncStart

    data object Review : SyncStart

    data object Run : SyncStart

    /** Its folder is between two places: nothing to do but wait, or to go on with the move where it stopped. */
    data class Moving(
        val isStuck: Boolean,
    ) : SyncStart

    data object TurnOn : SyncStart

    data class Unlock(
        val vault: VaultStatus,
    ) : SyncStart

    /** Whether there is anything to press. */
    val isOffered: Boolean get() = this != Moving(isStuck = false)

    companion object {
        fun of(
            sync: SyncOverview,
            syncs: SyncsState,
            places: PlacesState,
        ): SyncStart {
            val status = syncs.status(sync)
            if (status == SyncStatus.Syncing) return Stop
            if (status is SyncStatus.Moving) return Moving(status.isStuck)
            if (!sync.sync.settings.enabled) return TurnOn
            places.vaultToOpen(sync)?.let { return Unlock(it) }
            return if (status == SyncStatus.NeedsApproval) Review else Run
        }
    }
}

/**
 * What Ctrl R starts in a folder: every sync that carries it, is on, and is not running (SPEC §22.8). Each is started
 * the way its own button would.
 */
fun SyncsState.startsIn(
    places: PlacesState,
    locationId: Long,
    path: String,
): List<Pair<SyncOverview, SyncStart>> =
    carrying(places, locationId, path)
        .map { it.sync }
        .distinctBy { it.sync.id }
        // One whose folder is being moved is off only for that long: it is said, and not passed over.
        .filter { it.sync.settings.enabled || status(it) is SyncStatus.Moving }
        .map { it to SyncStart.of(it, this, places) }
        .filter { (_, start) -> start != SyncStart.Stop }

/** The vault a folder is in, whether it is a vault's whole inside or a folder of it. */
fun PlacesState.vaultAround(locationId: Long): VaultStatus? {
    val location = location(locationId)
    val inside = if (location?.hidden == true) location.parentLocationId else locationId
    return vaults.firstOrNull { it.vault.locationId == inside }
}

/**
 * The vault a person has to open before this sync can run: a locked one, or one that is open without what it cannot
 * read, through which nothing syncs (SPEC §10.4). One that syncs may open by themselves keeps nobody (SPEC §10.5).
 */
fun PlacesState.vaultToOpen(sync: SyncOverview): VaultStatus? =
    sync.ends.mapNotNull(::vaultAround).firstOrNull { it.opensForSyncs.not() }

private val VaultStatus.opensForSyncs: Boolean
    get() = if (unlocked) !skippingUnreadable else vault.keepPassword && vault.unattended
