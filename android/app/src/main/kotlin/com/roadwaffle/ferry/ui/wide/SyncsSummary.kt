package com.roadwaffle.ferry.ui.wide

import android.content.Context
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.words.SyncStatus

/** What the Syncs row says about every sync at once, as on an iPad. */
data class SyncsSummary(
    /** Syncs that get no further by themselves. */
    val needAttention: Int,
    val running: Int,
    val total: Int,
    val conflicts: Int,
) {
    /** The count beside the row. A conflict is something to look at as well. */
    val badge: Int get() = needAttention

    fun words(context: Context): String {
        val plurals = context.resources
        return when {
            total == 0 -> context.getString(R.string.settings_none)
            needAttention > 0 -> plurals.getQuantityString(R.plurals.need_attention, needAttention, needAttention)
            conflicts > 0 -> plurals.getQuantityString(R.plurals.conflicts_to_resolve, conflicts, conflicts)
            running > 0 -> context.getString(R.string.sidebar_syncing)
            else -> plurals.getQuantityString(R.plurals.syncs_count, total, total)
        }
    }

    companion object {
        fun of(
            statuses: List<SyncStatus>,
            conflicts: Int,
        ) = SyncsSummary(
            needAttention =
                statuses.count {
                    it == SyncStatus.NeedsApproval || it is SyncStatus.Failed || it is SyncStatus.Overdue ||
                        it == SyncStatus.Problems
                },
            running = statuses.count { it == SyncStatus.Syncing },
            total = statuses.size,
            conflicts = conflicts,
        )

        fun of(state: SyncsState) = of(state.syncs.map(state::status), state.syncs.sumOf { it.openConflicts.toInt() })
    }
}
