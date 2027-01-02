package com.roadwaffle.ferry.ui.wide

import com.roadwaffle.ferry.runtime.PlacesState
import uniffi.ferry_ffi.FavouritePlace

/** What a row of the sidebar shows beside it. Kept as text, so that it outlives the app. */
sealed interface Place {
    data class Folder(
        val locationId: Long,
        val path: String,
    ) : Place

    data object Recents : Place

    data object Syncs : Place

    data class Sync(
        val id: Long,
    ) : Place

    /** Settings, on a phone: beside the sidebar it is a card, and nowhere one is. */
    data object Elsewhere : Place

    val text: String
        get() =
            when (this) {
                is Folder -> "folder|$locationId|$path"
                Recents -> "recents"
                Syncs -> "syncs"
                is Sync -> "sync|$id"
                Elsewhere -> ""
            }

    companion object {
        fun of(text: String?): Place? {
            val parts = text.orEmpty().split('|', limit = 3)
            val id = parts.getOrNull(1)?.toLongOrNull()
            return when (parts[0]) {
                "folder" -> id?.let { Folder(it, parts.getOrElse(2) { "" }) }
                "recents" -> Recents
                "syncs" -> Syncs
                "sync" -> id?.let(::Sync)
                else -> null
            }
        }
    }
}

/** Which row of the sidebar is marked. */
data class Marked(
    val locationId: Long? = null,
    val favoriteId: Long? = null,
    val syncId: Long? = null,
    val syncs: Boolean = false,
    val recents: Boolean = false,
) {
    companion object {
        /** A favorite somebody came through is marked in place of its location, as on an iPad. */
        fun of(
            place: Place?,
            favorites: List<FavouritePlace>,
        ): Marked =
            when (place) {
                is Place.Folder -> {
                    val favorite =
                        favorites.firstOrNull {
                            it.isFolder && it.path.isNotEmpty() && it.locationId == place.locationId &&
                                it.path == place.path
                        }
                    if (favorite != null) Marked(favoriteId = favorite.id) else Marked(locationId = place.locationId)
                }

                is Place.Sync -> {
                    Marked(syncId = place.id)
                }

                Place.Syncs -> {
                    Marked(syncs = true)
                }

                Place.Recents -> {
                    Marked(recents = true)
                }

                Place.Elsewhere, null -> {
                    Marked()
                }
            }
    }
}

/** Whether what a place names is still there. */
fun Place.isThere(
    places: PlacesState,
    syncs: Set<Long>,
): Boolean =
    when (this) {
        is Place.Folder -> places.listed.any { it.id == locationId }
        is Place.Sync -> id in syncs
        Place.Recents, Place.Syncs -> true
        Place.Elsewhere -> false
    }

/** Whether it may be written down: a folder inside a vault may not, for its name alone is part of the vault. */
fun Place.mayBeKept(places: PlacesState): Boolean = this !is Place.Folder || places.mayRemember(locationId)

/** A folder and those above it, from the top: "a/b" is "", "a", "a/b". */
fun crumbs(path: String): List<String> =
    listOf("") + path.split('/').filter { it.isNotEmpty() }.runningReduce { above, name -> "$above/$name" }
