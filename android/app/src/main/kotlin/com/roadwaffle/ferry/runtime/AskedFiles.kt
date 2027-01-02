package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.FavouritePlace
import java.io.File
import java.io.IOException

/** Why Ferry does not take what another app names: a code, which is all that app learns. */
internal class Unwanted(
    val code: String,
) : Exception(code)

/**
 * The files another app may have Ferry copy (SPEC §21.2): whole files in the storage every file manager shows, and
 * nothing that a link leads to outside it. They are read and never changed.
 */
internal fun askedFiles(
    paths: List<String>,
    /** The phone's shared storage, and the cards that are in. */
    roots: List<File>,
): List<File> {
    if (paths.isEmpty()) throw Unwanted("files.none")
    if (paths.size > MOST_FILES) throw Unwanted("files.too_many")
    val inside = roots.map { it.canonicalFile }
    return paths.distinct().map { path ->
        val file =
            try {
                File(path).takeIf { it.isAbsolute }?.canonicalFile
            } catch (_: IOException) {
                null
            }
        file?.takeIf { one -> inside.any { one.startsWith(it) } && one.isFile && one.canRead() }
            ?: throw Unwanted("files.not_found")
    }
}

/** At most as many as can be shared to Ferry at a time. */
internal const val MOST_FILES = 100

/**
 * The favorite folders other apps may use, by number. None in a vault: an app must not be a way round a lock,
 * and the name of such a folder is not for a screen that stands outside it.
 */
internal val PlacesState.askable: List<FavouritePlace>
    get() = favourites.filter { it.isFolder && mayRemember(it.locationId) }
