package com.roadwaffle.ferry.words

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.RunRecord
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.StandingState
import uniffi.ferry_ffi.SyncAction
import uniffi.ferry_ffi.SyncGuard
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncSide
import uniffi.ferry_ffi.SyncStanding
import uniffi.ferry_ffi.SyncTrigger

/** The two sides of a sync by their own names, never "hub" and "target" (SPEC §22.4). */
data class SideNames(
    val first: String,
    val other: String,
) {
    fun of(side: SyncSide): String = if (side == SyncSide.HUB) first else other
}

/** A sync's state (SPEC §16.3). A waiting sync is never called failed. */
sealed interface SyncStatus {
    data object Off : SyncStatus

    data object Syncing : SyncStatus

    /** Its folder is between two places on this phone. */
    data class Moving(
        val isStuck: Boolean,
    ) : SyncStatus

    data object NeedsApproval : SyncStatus

    data class Waiting(
        val detail: String?,
    ) : SyncStatus

    data class Overdue(
        val waitingFor: String?,
    ) : SyncStatus

    data object Due : SyncStatus

    data class Failed(
        val code: String?,
    ) : SyncStatus

    data object Stopped : SyncStatus

    data object Problems : SyncStatus

    data object UpToDate : SyncStatus

    data object NotRunYet : SyncStatus

    companion object {
        /** What the core knows, as one state: what is happening now, then what is owed, then how the last run ended. */
        fun of(
            sync: SyncOverview,
            standing: SyncStanding?,
            isRunning: Boolean,
        ): SyncStatus {
            if (isRunning || sync.running) return Syncing
            if (!sync.sync.settings.enabled) return Off
            when (standing?.state) {
                StandingState.NEEDS_APPROVAL -> return NeedsApproval
                StandingState.OVERDUE -> return Overdue(standing.waitingFor)
                StandingState.WAITING -> return Waiting(standing.waitingFor)
                StandingState.DUE -> return Due
                else -> Unit
            }
            return ofLastRun(sync)
        }

        private fun ofLastRun(sync: SyncOverview): SyncStatus {
            val last = sync.lastRun ?: return NotRunYet
            return when (last.result) {
                RunResult.STOPPED_BY_GUARD -> NeedsApproval
                RunResult.WAITING -> Waiting(last.detail)
                RunResult.FAILED -> if (last.errorCode == "cancelled") Stopped else Failed(last.errorCode)
                RunResult.DONE_WITH_ISSUES -> Problems
                RunResult.DONE -> if (sync.openConflicts > 0u || sync.issues > 0u) Problems else UpToDate
                null -> Syncing
            }
        }
    }
}

@StringRes
fun SyncStatus.title(): Int =
    when (this) {
        SyncStatus.Off -> R.string.status_off
        is SyncStatus.Moving -> if (isStuck) R.string.status_move_stuck else R.string.status_moving
        SyncStatus.Syncing -> R.string.status_syncing
        SyncStatus.NeedsApproval -> R.string.status_needs_approval
        is SyncStatus.Waiting -> waitingWords(detail)
        is SyncStatus.Overdue -> R.string.status_overdue
        SyncStatus.Due -> R.string.status_due
        is SyncStatus.Failed -> R.string.status_failed
        SyncStatus.Stopped -> R.string.status_stopped
        SyncStatus.Problems -> R.string.status_problems
        SyncStatus.UpToDate -> R.string.status_up_to_date
        SyncStatus.NotRunYet -> R.string.status_not_run
    }

/** The code at the start of a run's detail; the core may write more after it. */
fun waitingCode(detail: String?): String = detail.orEmpty().takeWhile { it.isLetter() || it == '_' }.lowercase()

@StringRes
fun waitingWords(detail: String?): Int =
    if (detail.orEmpty().startsWith("locked.skipping_unreadable")) {
        R.string.waiting_skipping
    } else {
        when (waitingCode(detail)) {
            "locked" -> R.string.waiting_locked
            "offline" -> R.string.waiting_offline
            "not_on_wifi" -> R.string.waiting_wifi
            "wrong_wifi" -> R.string.waiting_named_wifi
            "not_charging" -> R.string.waiting_power
            "no_tailscale" -> R.string.waiting_tailscale
            "tailscale_off" -> R.string.error_tailscale
            "low_power" -> R.string.waiting_battery_saver
            "unreachable" -> R.string.waiting_server
            "out_of_time" -> R.string.waiting_out_of_time
            "retry_later" -> R.string.waiting_retry
            "foreground_only" -> R.string.waiting_open
            "due" -> R.string.status_due
            else -> R.string.waiting_other
        }
    }

@StringRes
fun waitingAdvice(detail: String?): Int =
    when (waitingCode(detail)) {
        "locked" -> R.string.waiting_locked_advice
        "offline", "unreachable" -> R.string.waiting_server_advice
        "tailscale_off" -> R.string.waiting_tailscale_advice
        "out_of_time" -> R.string.waiting_out_of_time_advice
        "retry_later" -> R.string.waiting_retry_advice
        else -> R.string.waiting_other_advice
    }

@StringRes
fun SyncMode.title(): Int =
    when (this) {
        SyncMode.TWO_WAY -> R.string.mode_two_way
        SyncMode.MIRROR -> R.string.mode_mirror
        SyncMode.ADD_ONLY -> R.string.mode_add_only
    }

@DrawableRes
fun SyncMode.icon(): Int = if (this == SyncMode.TWO_WAY) R.drawable.ic_swap_horiz else R.drawable.ic_arrow_forward

/** What the mode does, in one line, to stand under its title. */
@StringRes
fun SyncMode.oneLine(): Int =
    when (this) {
        SyncMode.TWO_WAY -> R.string.mode_two_way_line
        SyncMode.MIRROR -> R.string.mode_mirror_line
        SyncMode.ADD_ONLY -> R.string.mode_add_only_line
    }

/** Whether a sync has a trigger that fires with nobody there. */
fun SyncTrigger.isUnattended(): Boolean =
    when (this) {
        is SyncTrigger.Every, is SyncTrigger.Daily, is SyncTrigger.Cron, is SyncTrigger.OnChange,
        SyncTrigger.Automation,
        -> true

        SyncTrigger.Manual, SyncTrigger.OnOpen -> false
    }

/** Why a run stopped to ask, as a sentence that names the folders (SPEC §6.9). */
fun SyncGuard.sentence(
    context: Context,
    names: SideNames,
): String {
    val where = side?.let(names::of) ?: names.other
    val plurals = context.resources

    fun files(count: ULong?) = (count ?: 0u).toInt().let { plurals.getQuantityString(R.plurals.files, it, it) }
    return when (code) {
        "first_run" -> {
            context.getString(R.string.guard_first_run)
        }

        "first_run_conflicts" -> {
            context.getString(R.string.guard_conflicts, files(conflicts), names.first, names.other)
        }

        "unrelated_folders" -> {
            context.getString(R.string.guard_unrelated, names.first, names.other, files(toTarget), files(toHub))
        }

        "needs_preview" -> {
            context.getString(R.string.guard_changed)
        }

        "too_many_deletes" -> {
            context.getString(
                R.string.guard_deletes,
                (removes ?: 0u).toLong(),
                (files ?: 0u).toLong(),
                where,
                (percent ?: 0u).toInt(),
            )
        }

        "empty_side" -> {
            context.getString(R.string.guard_empty, where)
        }

        "identity" -> {
            context.getString(R.string.guard_identity, where)
        }

        "no_space" -> {
            context.getString(
                R.string.guard_space,
                where,
                bytes(context, needed ?: 0u),
                bytes(context, available ?: 0u),
            )
        }

        else -> {
            message
        }
    }
}

/** What is done to one file, with the folder it is done in: "Copy to NAS". */
fun SyncAction.words(
    context: Context,
    side: SyncSide?,
    names: SideNames,
): String {
    val place = side?.let(names::of) ?: names.other
    return when (this) {
        SyncAction.COPY -> context.getString(R.string.action_copy, place)
        SyncAction.TRASH -> context.getString(R.string.action_trash, place)
        SyncAction.DELETE -> context.getString(R.string.action_delete, place)
        SyncAction.RENAME -> context.getString(R.string.action_rename, place)
        SyncAction.CREATE_DIR -> context.getString(R.string.action_new_folder, place)
        SyncAction.REMOVE_DIR -> context.getString(R.string.action_remove_folder, place)
        SyncAction.RECORD -> context.getString(R.string.action_record)
        SyncAction.FORGET -> context.getString(R.string.action_forget)
        SyncAction.CONFLICT -> context.getString(R.string.action_conflict)
        SyncAction.SKIP -> context.getString(R.string.action_skip)
    }
}

/** A run in one plain line (SPEC §5.6): "14 to NAS, 2 to This Phone, 1 conflict". */
fun RunRecord.line(
    context: Context,
    names: SideNames,
): String {
    val parts = mutableListOf<String>()

    fun add(
        count: ULong,
        @StringRes words: Int,
        vararg more: Any,
    ) {
        if (count > 0u) parts += context.getString(words, count.toLong(), *more)
    }
    add(counts.filesToTarget, R.string.run_to, names.other)
    add(counts.filesToHub, R.string.run_to, names.first)
    add(counts.trashed, R.string.run_trashed)
    add(counts.renamed, R.string.run_renamed)
    if (counts.conflicts > 0u) {
        val count = counts.conflicts.toInt()
        parts += context.resources.getQuantityString(R.plurals.conflicts, count, count)
    }
    add(counts.failed, R.string.run_failed)
    add(counts.skipped, R.string.run_skipped)
    if (parts.isNotEmpty()) return parts.joinToString(", ")
    return context.getString(
        when (result) {
            RunResult.DONE, RunResult.DONE_WITH_ISSUES -> R.string.run_nothing
            RunResult.WAITING -> waitingWords(detail)
            RunResult.STOPPED_BY_GUARD -> R.string.run_needs_approval
            RunResult.FAILED -> if (errorCode == "cancelled") R.string.status_stopped else R.string.status_failed
            null -> R.string.status_syncing
        },
    )
}
