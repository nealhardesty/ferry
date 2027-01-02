package com.roadwaffle.ferry.words

import android.content.Context
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.NoticeKind
import uniffi.ferry_ffi.NoticeRecord

/** What a notification says. Never a file's name, a path or an address (SPEC §21.4). */
data class NoticeText(
    val title: String,
    val body: String,
)

fun NoticeRecord.text(context: Context): NoticeText {
    val name = syncName ?: context.getString(R.string.notice_a_sync)
    val many = count.toInt()
    val plurals = context.resources
    return when (kind) {
        NoticeKind.OVERDUE -> {
            NoticeText(
                context.getString(R.string.notice_overdue, name),
                detail?.takeIf { it.isNotEmpty() }?.let {
                    context.getString(R.string.notice_overdue_waiting, context.getString(waitingWords(it)))
                } ?: context.getString(R.string.notice_overdue_body),
            )
        }

        NoticeKind.NEEDS_APPROVAL -> {
            NoticeText(
                context.getString(R.string.notice_approval, name),
                context.getString(approvalWords(detail)) + " " + context.getString(R.string.notice_nothing_changed),
            )
        }

        NoticeKind.CONFLICT -> {
            NoticeText(
                plurals.getQuantityString(R.plurals.notice_conflict, many, name, many),
                context.getString(R.string.notice_conflict_body),
            )
        }

        NoticeKind.RUN_FAILED -> {
            NoticeText(
                context.getString(R.string.notice_failed, name),
                detail?.let { code ->
                    val problem = failure(code)
                    context.getString(problem.headline) + " " + context.getString(problem.advice)
                } ?: context.getString(R.string.notice_failed_body),
            )
        }

        NoticeKind.NEEDS_SIGN_IN -> {
            NoticeText(
                context.getString(R.string.notice_sign_in, name),
                context.getString(R.string.notice_sign_in_body),
            )
        }

        NoticeKind.LOCKED_VAULT -> {
            NoticeText(
                context.getString(R.string.notice_vault, name),
                context.getString(R.string.waiting_locked_advice),
            )
        }

        NoticeKind.REPO_ATTENTION -> {
            NoticeText(
                context.getString(
                    R.string.notice_repository,
                    repoName ?: context.getString(R.string.notice_a_repository),
                ),
                detail?.takeIf { it.isNotEmpty() }?.let { code ->
                    val problem = failure(code)
                    context.getString(problem.headline) + " " + context.getString(problem.advice)
                } ?: context.getString(R.string.notice_repository_body),
            )
        }

        NoticeKind.RUN_FINISHED -> {
            NoticeText(
                context.getString(R.string.notice_finished, name),
                plurals.getQuantityString(R.plurals.notice_finished_body, many, many),
            )
        }
    }
}

/** Why a run stopped to ask, from the guards' codes with commas between: the gravest first. */
fun approvalWords(guards: String?): Int {
    val codes = guards.orEmpty().split(',').map { it.trim() }
    return when {
        "too_many_deletes" in codes -> R.string.notice_guard_deletes
        "empty_side" in codes -> R.string.notice_guard_empty
        "identity" in codes -> R.string.notice_guard_identity
        "no_space" in codes -> R.string.notice_guard_space
        "first_run_conflicts" in codes -> R.string.notice_guard_conflicts
        "unrelated_folders" in codes -> R.string.notice_guard_unrelated
        "first_run" in codes -> R.string.notice_guard_first
        "needs_preview" in codes -> R.string.notice_guard_changed
        else -> R.string.notice_guard_other
    }
}
