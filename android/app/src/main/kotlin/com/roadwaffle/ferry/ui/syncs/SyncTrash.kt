package com.roadwaffle.ferry.ui.syncs

import com.roadwaffle.ferry.words.problem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.SyncSide
import uniffi.ferry_ffi.TrashRecord
import uniffi.ferry_ffi.TrashSummary
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

internal data class TrashItem(
    val locationId: Long,
    val entry: TrashRecord,
)

/** What went into the trash of one place on one day: "what did Tuesday's run remove?" is what it is opened for. */
internal data class TrashDay(
    val locationId: Long,
    val day: LocalDate,
    val items: List<TrashItem>,
) {
    val bytes: ULong get() = items.sumOf { it.entry.size ?: 0u }
}

/** What came of putting back a whole day. */
internal data class PutBack(
    val back: Int,
    /** Something is where these were, and they stay in the trash. */
    val stayed: Int,
)

internal data class SyncTrash(
    val days: List<TrashDay>,
    val summary: TrashSummary,
) {
    companion object {
        private const val PAGE = 500u
        private const val MOST = 2000

        /** What is in the trash of every folder of a sync. */
        suspend fun read(
            core: CoreInterface,
            syncId: Long,
        ): SyncTrash {
            val sync = core.sync(syncId)
            val items =
                sync.targets.flatMap { target ->
                    val found = mutableListOf<TrashItem>()
                    var after: Long? = null
                    do {
                        val page = core.syncTrash(target.pairId, after, PAGE)
                        page.entries.mapTo(found) {
                            val first = it.side == SyncSide.HUB
                            TrashItem(if (first) sync.sync.settings.hubLocationId else target.locationId, it)
                        }
                        after = page.next
                    } while (after != null && found.size < MOST)
                    found
                }
            return SyncTrash(byDay(items, ZoneId.systemDefault()), core.syncTrashSummary(syncId))
        }

        /** The newest day first, and in it the newest first. */
        fun byDay(
            items: List<TrashItem>,
            zone: ZoneId,
        ): List<TrashDay> =
            items
                .groupBy { it.locationId to Instant.ofEpochMilli(it.entry.trashedMs).atZone(zone).toLocalDate() }
                .map { (key, ofDay) ->
                    TrashDay(key.first, key.second, ofDay.sortedByDescending { it.entry.trashedMs })
                }.sortedWith(compareByDescending<TrashDay> { it.day }.thenBy { it.locationId })

        /**
         * Puts back what one day's runs removed, one at a time. What has something in its way stays in the trash and
         * is counted; anything else that goes wrong, such as a server that is away, ends it and is said.
         */
        suspend fun putBack(
            core: CoreInterface,
            day: TrashDay,
        ): PutBack {
            var back = 0
            day.items.forEach { (_, entry) ->
                try {
                    core.restoreTrash(entry.pairId, entry.id)
                    back += 1
                } catch (error: Exception) {
                    if (error.problem().code != IN_THE_WAY) throw error
                }
            }
            return PutBack(back, day.items.size - back)
        }

        private const val IN_THE_WAY = "sync.trash.in-the-way"
    }
}
