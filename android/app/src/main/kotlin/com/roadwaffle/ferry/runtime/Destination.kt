package com.roadwaffle.ferry.runtime

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow

/** Where Ferry is asked to open from outside: by a notification, a link, or a shortcut on its icon. */
sealed interface Destination {
    data object Syncs : Destination

    data object Transfers : Destination

    data object Recents : Destination

    /** A folder, or the file at that path. */
    data class Folder(
        val locationId: Long,
        val path: String,
    ) : Destination

    /** A sync a link asks to run: it opens, and asks. */
    data class AskToRun(
        val id: Long,
    ) : Destination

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

    /** The screen that asks for a vault's password, or the vault itself when it is open. */
    data class Vault(
        val id: Long,
        /** Another app asked for it: nothing is asked of the person before they touch something here. */
        val byApp: Boolean = false,
    ) : Destination

    /** A favorite folder, which may have been removed or moved since. */
    data class Favorite(
        val id: Long,
    ) : Destination

    data class Repository(
        val id: Long,
        val page: RepositoryPage = RepositoryPage.HOME,
    ) : Destination

    companion object {
        /** Waits here until there is a screen to go to; whoever goes there clears it. */
        val pending = MutableStateFlow<Destination?>(null)

        /** The sync whose screen has yet to ask whether it should run, because a link said so. */
        val asksToRun = MutableStateFlow<Long?>(null)

        private const val GO = "go"
        private const val ID = "id"

        /**
         * The name of the screen for Ferry itself, which no other app can start. Any app can start MainActivity,
         * and with any extras: from there only a link, or something shared, is taken.
         */
        private const val FROM_FERRY = "com.roadwaffle.ferry.FromFerry"

        /** What starts Ferry there. */
        fun opening(
            context: Context,
            to: Destination,
        ): Intent {
            val (word, id) =
                when (to) {
                    Syncs -> "syncs" to 0L
                    Transfers -> "transfers" to 0L
                    Recents -> "recents" to 0L
                    is Folder -> error("a folder is opened by a link")
                    is AskToRun -> error("only a link asks")
                    is Connection -> "connection" to to.id
                    is Sync -> "sync" to to.id
                    is Review -> "review" to to.id
                    is Conflicts -> "conflicts" to to.id
                    is Vault -> (if (to.byApp) "vault-asked" else "vault") to to.id
                    is Favorite -> "favorite" to to.id
                    is Repository -> "repository" to to.id
                }
            return Intent()
                .setComponent(ComponentName(context, FROM_FERRY))
                .setAction("$word.$id") // extras alone do not make two intents different
                .putExtra(GO, word)
                .putExtra(ID, id)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }

        fun intent(
            context: Context,
            to: Destination,
        ): PendingIntent =
            PendingIntent.getActivity(
                context,
                0,
                opening(context, to),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

        fun of(intent: Intent?): Destination? {
            if (intent?.component?.className != FROM_FERRY) return null
            val id = intent.getLongExtra(ID, 0L)
            return when (intent.getStringExtra(GO)) {
                "syncs" -> Syncs
                "transfers" -> Transfers
                "recents" -> Recents
                "connection" -> Connection(id)
                "sync" -> Sync(id)
                "review" -> Review(id)
                "conflicts" -> Conflicts(id)
                "vault" -> Vault(id)
                "vault-asked" -> Vault(id, byApp = true)
                "favorite" -> Favorite(id)
                "repository" -> Repository(id)
                else -> null
            }
        }
    }
}
