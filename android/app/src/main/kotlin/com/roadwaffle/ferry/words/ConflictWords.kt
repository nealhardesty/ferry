package com.roadwaffle.ferry.words

import android.content.Context
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.viewers.Viewer
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictKind
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.ConflictResolution
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncSide
import kotlin.math.abs

@StringRes
internal fun ConflictKind.title(): Int =
    when (this) {
        ConflictKind.BOTH_CHANGED -> R.string.conflict_both_changed
        ConflictKind.UNKNOWN_IN_MIRROR -> R.string.conflict_unknown
        ConflictKind.EMPTY_REPLACEMENT -> R.string.conflict_emptied
        ConflictKind.TYPE_CHANGED -> R.string.conflict_type
    }

/** Why Ferry asks, in a sentence or two. */
internal fun ConflictKind.explanation(
    context: Context,
    names: SideNames,
): String =
    when (this) {
        ConflictKind.BOTH_CHANGED -> context.getString(R.string.conflict_both_changed_why, names.first, names.other)
        ConflictKind.UNKNOWN_IN_MIRROR -> context.getString(R.string.conflict_unknown_why, names.other, names.first)
        ConflictKind.EMPTY_REPLACEMENT -> context.getString(R.string.conflict_emptied_why)
        ConflictKind.TYPE_CHANGED -> context.getString(R.string.conflict_type_why)
    }

/** What was done about it. */
internal fun ConflictResolution?.words(
    context: Context,
    names: SideNames,
): String =
    when (this) {
        ConflictResolution.KEEP_HUB -> context.getString(R.string.conflict_kept, names.first)
        ConflictResolution.KEEP_TARGET -> context.getString(R.string.conflict_kept, names.other)
        ConflictResolution.KEEP_BOTH -> context.getString(R.string.conflict_kept_both)
        ConflictResolution.GONE -> context.getString(R.string.conflict_gone)
        null -> context.getString(R.string.conflicts_resolved)
    }

/** The side a choice keeps; `null` for both. */
internal val ConflictChoice.side: SyncSide?
    get() =
        when (this) {
            ConflictChoice.KEEP_HUB -> SyncSide.HUB
            ConflictChoice.KEEP_TARGET -> SyncSide.TARGET
            ConflictChoice.KEEP_BOTH -> null
        }

/** The choices there are. A folder is never replaced by a file or the other way, and what is not there cannot be kept. */
internal fun ConflictRecord.choices(): List<ConflictChoice> =
    ConflictChoice.entries.filter {
        when (it) {
            ConflictChoice.KEEP_HUB -> !isFolder && hub.size != null
            ConflictChoice.KEEP_TARGET -> !isFolder && target.size != null
            ConflictChoice.KEEP_BOTH -> true
        }
    }

/** Whether a choice deletes a version that nothing keeps. Taken to, too, when the sync's settings are not known. */
internal fun ConflictRecord.deletesForGood(
    choice: ConflictChoice,
    sync: SyncDraft?,
): Boolean {
    if (choice == ConflictChoice.KEEP_BOTH || sync?.useTrash == true) return false
    // Such a sync never changes its first folder: the other's file is left as it is, and out of the sync.
    return !(choice == ConflictChoice.KEEP_TARGET && sync != null && sync.mode != SyncMode.TWO_WAY)
}

/** What the choices do, said before one is made. */
internal enum class Consequence { ONLY_BOTH, ONE_WAY, ONE_WAY_NO_TRASH, NO_TRASH, TRASH }

internal fun ConflictRecord.consequence(sync: SyncDraft?): Consequence {
    val trash = sync?.useTrash == true
    val oneWay = sync != null && sync.mode != SyncMode.TWO_WAY
    return when {
        isFolder -> Consequence.ONLY_BOTH
        oneWay -> if (trash) Consequence.ONE_WAY else Consequence.ONE_WAY_NO_TRASH
        trash -> Consequence.TRASH
        else -> Consequence.NO_TRASH
    }
}

internal fun ConflictRecord.consequence(
    context: Context,
    names: SideNames,
    sync: SyncDraft?,
): String =
    when (consequence(sync)) {
        Consequence.ONLY_BOTH -> {
            context.getString(R.string.conflict_only_both)
        }

        Consequence.ONE_WAY -> {
            context.getString(R.string.conflict_one_way, names.first, names.other)
        }

        Consequence.ONE_WAY_NO_TRASH -> {
            context.getString(R.string.conflict_one_way_no_trash, names.first, names.other)
        }

        Consequence.NO_TRASH -> {
            context.getString(R.string.conflict_no_trash)
        }

        Consequence.TRASH -> {
            val days = sync?.trashDays?.toInt() ?: 0
            context.resources.getQuantityString(R.plurals.conflict_trash, days, days)
        }
    }

/** Some stores keep a time to two seconds only (SPEC §6.7). */
private const val SAME_TIME_MS = 2000L

/** Which version was changed later, when both say when and the two are really apart. */
internal fun ConflictRecord.newer(): SyncSide? {
    val first = hub.modifiedMs ?: return null
    val other = target.modifiedMs ?: return null
    if (abs(first - other) <= SAME_TIME_MS) return null
    return if (first > other) SyncSide.HUB else SyncSide.TARGET
}

/** Whether a file of this name is text, by what Ferry shows it with. */
internal fun isText(path: String): Boolean = Viewer.of(path) in listOf(Viewer.TEXT, Viewer.PAGE)

/** Whether there are lines to compare: text in both folders, and something in one of them. */
internal fun ConflictRecord.isComparableText(): Boolean {
    val first = hub.size ?: return false
    val other = target.size ?: return false
    return !isFolder && (first > 0u || other > 0u) && isText(path)
}
