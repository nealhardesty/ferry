package com.roadwaffle.ferry.words

import android.content.Context
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.PairPlan
import uniffi.ferry_ffi.PlanItemRecord
import uniffi.ferry_ffi.SyncAction
import uniffi.ferry_ffi.SyncGuard

/** What tripped, in a few words, over the sentence with its numbers. */
@StringRes
fun SyncGuard.title(): Int =
    when (code) {
        "first_run" -> R.string.guard_title_first_run
        "first_run_conflicts" -> R.string.guard_title_conflicts
        "unrelated_folders" -> R.string.guard_title_unrelated
        "needs_preview" -> R.string.guard_title_changed
        "too_many_deletes" -> R.string.guard_title_deletes
        "empty_side" -> R.string.guard_title_empty
        "identity" -> R.string.guard_title_identity
        "no_space" -> R.string.guard_title_space
        else -> R.string.status_needs_approval
    }

/** The action as a filter names it. */
@StringRes
fun SyncAction.filterTitle(): Int =
    when (this) {
        SyncAction.COPY -> R.string.filter_copies
        SyncAction.TRASH -> R.string.filter_trash
        SyncAction.DELETE -> R.string.filter_deletions
        SyncAction.RENAME -> R.string.filter_renames
        SyncAction.CREATE_DIR -> R.string.filter_new_folders
        SyncAction.REMOVE_DIR -> R.string.filter_removed_folders
        SyncAction.RECORD -> R.string.filter_same
        SyncAction.FORGET -> R.string.filter_forgotten
        SyncAction.CONFLICT -> R.string.filter_conflicts
        SyncAction.SKIP -> R.string.filter_skipped
    }

@DrawableRes
fun SyncAction.icon(): Int =
    when (this) {
        SyncAction.COPY -> R.drawable.ic_arrow_circle_right
        SyncAction.TRASH, SyncAction.DELETE -> R.drawable.ic_delete
        SyncAction.RENAME -> R.drawable.ic_edit
        SyncAction.CREATE_DIR -> R.drawable.ic_create_new_folder
        SyncAction.REMOVE_DIR -> R.drawable.ic_folder
        SyncAction.RECORD -> R.drawable.ic_check_circle
        SyncAction.FORGET -> R.drawable.ic_do_not_disturb_on
        SyncAction.CONFLICT -> R.drawable.ic_fork_right
        SyncAction.SKIP -> R.drawable.ic_skip_next
    }

/** What would be done to one file, with where it comes from and how large it is. */
fun PlanItemRecord.words(
    context: Context,
    names: SideNames,
): String {
    val act = action.words(context, side, names)
    val what = fromPath?.let { context.getString(R.string.plan_from, act, it) } ?: act
    return if (bytes > 0u) context.getString(R.string.run_with_size, what, bytes(context, bytes)) else what
}

/** Why: from the planner's code. A code with no words here is said as the core says it. */
fun PlanItemRecord.why(
    context: Context,
    names: SideNames,
): String = reasons[reasonCode]?.let { context.getString(it, names.first, names.other) } ?: reason

internal val reasons: Map<String, Int> =
    mapOf(
        "new_on_hub" to R.string.reason_new_first,
        "changed_on_hub" to R.string.reason_changed_first,
        "new_on_target" to R.string.reason_new_other,
        "changed_on_target" to R.string.reason_changed_other,
        "deleted_on_hub" to R.string.reason_deleted_first,
        "deleted_on_target" to R.string.reason_deleted_other,
        "missing_on_target" to R.string.reason_missing_other,
        "mirror_restores" to R.string.reason_mirror_restores,
        "change_beats_delete" to R.string.reason_change_beats_delete,
        "same_content" to R.string.reason_same_content,
        "already_in_sync" to R.string.reason_in_sync,
        "gone_from_both" to R.string.reason_gone_both,
        "let_go" to R.string.reason_let_go,
        "hub_wins_in_mirror" to R.string.reason_mirror_wins,
        "both_changed" to R.string.reason_both_changed,
        "conflict_copy" to R.string.reason_conflict_copy,
        "conflict_hub_version" to R.string.reason_conflict_first,
        "rule_hub_wins" to R.string.reason_rule_first,
        "rule_target_wins" to R.string.reason_rule_other,
        "rule_newest_wins" to R.string.reason_rule_newest,
        "unknown_in_mirror" to R.string.reason_unknown_mirror,
        "empty_replacement" to R.string.reason_empty,
        "type_changed" to R.string.reason_type_changed,
        "replaced_by_folder" to R.string.reason_by_folder,
        "replaced_by_file" to R.string.reason_by_file,
        "renamed_on_hub" to R.string.reason_renamed_first,
        "renamed_on_target" to R.string.reason_renamed_other,
        "new_folder" to R.string.reason_new_folder,
        "folder_deleted" to R.string.reason_folder_deleted,
        "link" to R.string.reason_link,
        "name_not_allowed" to R.string.reason_name,
        "read_only" to R.string.reason_read_only,
        "exclusion_removed" to R.string.reason_exclusion,
    )

/**
 * What keeps a folder's changes from being listed when it is no wait: a folder that is gone, a sign-in that no longer
 * works. The core gives the code of either in the same place.
 */
internal fun PairPlan.failure(): Problem? =
    waiting
        ?.takeIf { code -> waitingWords(code) == R.string.waiting_other && isError(waitingCode(code)) }
        // After the colon the core says which side.
        ?.let { failure(it.substringBefore(':')) }

private fun isError(code: String) = ErrorKind.entries.any { it.name.lowercase() == code }
