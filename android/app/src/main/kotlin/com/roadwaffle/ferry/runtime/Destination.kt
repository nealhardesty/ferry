package com.roadwaffle.ferry.runtime

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import com.roadwaffle.ferry.MainActivity
import kotlinx.coroutines.flow.MutableStateFlow

/** Where Ferry is asked to open from outside: a notification. */
sealed interface Destination {
    data object Syncs : Destination

    data object Transfers : Destination

    /** Where a sign-in that was refused is mended. */
    data class Connection(
        val id: Long,
    ) : Destination

    data class Sync(
        val id: Long,
    ) : Destination

    data class Review(
        val id: Long,
    ) : Destination

    data class Conflicts(
        val id: Long,
    ) : Destination

    data class Repository(
        val id: Long,
        val page: RepositoryPage = RepositoryPage.HOME,
    ) : Destination

    companion object {
        /** Waits here until there is a screen to go to; whoever goes there clears it. */
        val pending = MutableStateFlow<Destination?>(null)

        private const val GO = "go"
        private const val ID = "id"

        fun intent(
            context: Context,
            to: Destination,
        ): PendingIntent {
            val (word, id) =
                when (to) {
                    Syncs -> "syncs" to 0L
                    Transfers -> "transfers" to 0L
                    is Connection -> "connection" to to.id
                    is Sync -> "sync" to to.id
                    is Review -> "review" to to.id
                    is Conflicts -> "conflicts" to to.id
                    is Repository -> "repository" to to.id
                }
            val open =
                Intent(context, MainActivity::class.java)
                    .setAction("$word.$id") // extras alone do not make two intents different
                    .putExtra(GO, word)
                    .putExtra(ID, id)
                    .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            return PendingIntent.getActivity(
                context,
                0,
                open,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }

        fun of(intent: Intent?): Destination? {
            val id = intent?.getLongExtra(ID, 0L) ?: return null
            return when (intent.getStringExtra(GO)) {
                "syncs" -> Syncs
                "transfers" -> Transfers
                "connection" -> Connection(id)
                "sync" -> Sync(id)
                "review" -> Review(id)
                "conflicts" -> Conflicts(id)
                "repository" -> Repository(id)
                else -> null
            }
        }
    }
}
