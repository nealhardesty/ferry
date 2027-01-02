package com.roadwaffle.ferry.ui.syncs

import uniffi.ferry_ffi.ExclusionRecord
import uniffi.ferry_ffi.SkippedFolder
import uniffi.ferry_ffi.SyncSide

/** What a sync leaves alone, as rows: the folders with a file that says so, then what Ferry remembers. */
sealed interface NotSynced {
    val path: String
    val isFolder: Boolean

    /** The side it is about; `null` is every one. */
    val pairId: Long?
    val key: String

    data class ByFile(
        val folder: SkippedFolder,
    ) : NotSynced {
        override val path get() = folder.path
        override val isFolder get() = true

        /** A file in the first folder counts for every other. */
        override val pairId get() = folder.pairId.takeIf { folder.side == SyncSide.TARGET }
        override val key get() = "${folder.locationId}:$path"
    }

    data class ByFerry(
        val record: ExclusionRecord,
    ) : NotSynced {
        override val path get() = record.path
        override val isFolder get() = record.isFolder
        override val pairId get() = record.pairId
        override val key get() = "remembered-${record.id}"
    }

    /** Whether copies may be there to remove. Not those of a whole side: they are the sync's. */
    val mayHaveCopies: Boolean
        get() = isFolder && path.isNotEmpty() && (this as? ByFerry)?.record?.keptCopies != false

    companion object {
        /** One file in the first folder speaks for every other: one row. */
        fun of(
            folders: List<SkippedFolder>,
            exclusions: List<ExclusionRecord>,
        ): List<NotSynced> =
            folders.map(::ByFile).distinctBy { it.key }.sortedBy { it.path.lowercase() } +
                exclusions.map(::ByFerry)
    }
}
