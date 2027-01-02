package com.roadwaffle.ferry.ui.viewers

import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.drive.withContent
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ItemPlace

/**
 * Which files of a folder one can be swiped to from [path], in the folder's own order; it alone when it is not
 * there. Texts are not among them: a swipe there selects, and no change is to be lost by one.
 */
fun showable(
    items: List<BrowseItem>,
    path: String,
): List<String> =
    items
        .filter {
            it.kind == ItemKind.FILE && !it.isDamaged && !it.isFerryInternal && it.source == null &&
                Viewer.of(it.path)?.content != null
        }.map { it.path }
        .takeIf { path in it }
        ?: listOf(path)

/**
 * The files around this one, as its folder was last listed: however the file was reached, and again after Ferry
 * was ended. The file itself does not wait for a server, so no server is asked.
 */
suspend fun Ferry.around(
    locationId: Long,
    path: String,
): List<String> {
    val found =
        withTimeoutOrNull(PATIENCE_MS) {
            try {
                val items = mutableListOf<BrowseItem>()
                var offset: UInt? = 0u
                while (offset != null) {
                    val page =
                        core.browse(
                            BrowseRequest(
                                locationId = locationId,
                                path = parentPath(path),
                                sort = null,
                                showHidden = null,
                                mode = BrowseMode.CACHE_ONLY,
                                offset = offset,
                                limit = PAGE,
                            ),
                        )
                    items += page.items
                    offset = page.nextOffset
                }
                places.state.value.withContent(items)
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                null
            }
        }
    return showable(found.orEmpty(), path)
}

private const val PAGE = 1000u
private const val PATIENCE_MS = 1500L

/** The same for a file in a zip: those beside it in there. */
suspend fun Ferry.aroundIn(
    archive: ItemPlace,
    entry: String,
): List<String> {
    var beside = emptyList<String>()
    quietly {
        beside =
            core
                .listArchive(archive, parentPath(entry), null)
                .items
                .map { it.path }
                .filter { Viewer.of(it)?.content != null }
    }
    return if (entry in beside) beside else listOf(entry)
}
