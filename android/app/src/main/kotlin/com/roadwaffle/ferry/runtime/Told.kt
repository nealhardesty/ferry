package com.roadwaffle.ferry.runtime

import android.content.Context
import androidx.annotation.StringRes
import androidx.core.app.NotificationManagerCompat
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.NoticeKind

/**
 * What Ferry has to tell, each with its setting (SPEC §21.4) and a channel of its own in Android's settings, where
 * its sound is chosen. The setting decides whether Ferry says it at all; the channel, whether Android shows it.
 */
enum class Told(
    val setting: String,
    @StringRes val title: Int,
    val quiet: Boolean = false,
) {
    OVERDUE("sync.notify_overdue", R.string.tell_overdue),
    APPROVAL("notify.needs_approval", R.string.tell_approval),
    CONFLICT("notify.conflict", R.string.tell_conflict),
    FAILED("notify.run_failed", R.string.tell_failed),
    VAULT("notify.locked_vault", R.string.tell_vault),
    FINISHED("notify.run_finished", R.string.tell_finished, quiet = true),
    ;

    val channel = "tell.${name.lowercase()}"

    /** Whether Android lets it through. The person can close one channel and leave the others. */
    fun isOpen(context: Context): Boolean =
        NotificationManagerCompat.from(context).getNotificationChannelCompat(channel)?.importance !=
            NotificationManagerCompat.IMPORTANCE_NONE

    companion object {
        /** [detail] is the notice's: for a repository, why it needs somebody. */
        fun of(
            kind: NoticeKind,
            detail: String? = null,
        ): Told =
            when (kind) {
                NoticeKind.OVERDUE -> OVERDUE
                NoticeKind.NEEDS_APPROVAL -> APPROVAL
                NoticeKind.CONFLICT -> CONFLICT
                NoticeKind.RUN_FAILED, NoticeKind.NEEDS_SIGN_IN -> FAILED
                NoticeKind.LOCKED_VAULT -> VAULT
                NoticeKind.RUN_FINISHED -> FINISHED
                NoticeKind.REPO_ATTENTION -> if (isBothChanged(detail)) CONFLICT else FAILED
            }

        /** The core's reasons for a repository whose two sides have both changed. */
        private fun isBothChanged(detail: String?) =
            detail != null && (detail.startsWith("git.conflict") || detail == "git.remote.rewritten")
    }
}
