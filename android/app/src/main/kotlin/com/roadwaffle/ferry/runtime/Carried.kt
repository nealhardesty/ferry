package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.SyncOverview

/** A folder or file that a sync carries, as that sync knows it. */
data class Carried(
    val sync: SyncOverview,
    /** The pair whose other folder it is in; `null` when it is in the first, which every pair shares. */
    val pairId: Long?,
    /** Its path inside that side of the sync; empty for the side itself. */
    val path: String,
)

/** Every sync that has this place as one of its folders, or inside one (SPEC §16.1). */
fun SyncsState.carrying(
    places: PlacesState,
    locationId: Long,
    path: String,
): List<Carried> =
    syncs.flatMap { sync ->
        val sides =
            listOf(sync.sync.settings.hubLocationId to null) + sync.targets.map { it.locationId to it.pairId }
        sides.mapNotNull { (side, pair) ->
            inside(places, side, locationId, path)?.let { Carried(sync, pair, it) }
        }
    }

/** The path inside a sync's side, when the place is there; a side is often a hidden location for a folder of another. */
private fun inside(
    places: PlacesState,
    side: Long,
    locationId: Long,
    path: String,
): String? {
    if (side == locationId) return path
    val location = places.location(side) ?: return null
    val base = location.folder
    return when {
        !location.hidden || location.parentLocationId != locationId -> null
        path == base -> ""
        path.startsWith("$base/") -> path.removePrefix("$base/")
        else -> null
    }
}
