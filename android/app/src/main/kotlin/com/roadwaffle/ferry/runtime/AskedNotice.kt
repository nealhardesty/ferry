package com.roadwaffle.ferry.runtime

import android.annotation.SuppressLint
import android.content.Context
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.roadwaffle.ferry.R

/**
 * Another app wants something that only the person can do (SPEC §21.2). Android lets no app come to the front from
 * a broadcast, and Ferry would not want to: somebody may be at work in it. So it is said, and a tap leads there.
 */
internal object AskedNotice {
    private const val CHANNEL = "asked"
    private const val ID = 3

    /** Whether it could be told, as the answer to the app that asks. */
    fun tell(
        context: Context,
        to: Destination,
        places: PlacesState,
    ): Answer {
        val vault = (to as? Destination.Vault)?.let { one -> places.vaults.firstOrNull { it.vault.id == one.id } }
        val told =
            if (vault != null) {
                // A vault's name may be in a notification; a folder's may not (SPEC §21.4).
                post(
                    context,
                    "vault.${vault.vault.id}",
                    context.getString(R.string.asked_vault, vault.vault.name),
                    context.getString(R.string.asked_vault_body),
                    to,
                    R.string.vault_unlock,
                )
            } else {
                post(
                    context,
                    "folder",
                    context.getString(R.string.asked_folder),
                    context.getString(R.string.asked_folder_body),
                    to,
                    R.string.key_open,
                )
            }
        return if (told) Answer(Answer.TOLD) else Answer(Answer.FAILED, "notifications_off")
    }

    /** A copy another app began waits for an answer. */
    fun question(context: Context) =
        post(
            context,
            "question",
            context.getString(R.string.asked_question),
            context.getString(R.string.asked_question_body),
            Destination.Transfers,
            R.string.key_open,
        )

    @SuppressLint("MissingPermission") // isAllowed has asked.
    private fun post(
        context: Context,
        tag: String,
        title: String,
        body: String,
        to: Destination,
        button: Int,
    ): Boolean {
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannel(
            NotificationChannelCompat
                .Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_DEFAULT)
                .setName(context.getString(R.string.asked_channel))
                .build(),
        )
        val closed =
            manager.getNotificationChannelCompat(CHANNEL)?.importance == NotificationManagerCompat.IMPORTANCE_NONE
        if (!Notices.isAllowed(context) || closed) return false
        val open = Destination.intent(context, to)
        manager.notify(
            tag,
            ID,
            NotificationCompat
                .Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_lock_open.takeIf { to is Destination.Vault } ?: R.drawable.ic_folder_open)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setContentIntent(open)
                .addAction(0, context.getString(button), open)
                .setAutoCancel(true)
                .build(),
        )
        return true
    }
}
