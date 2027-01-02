package com.roadwaffle.ferry.runtime

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.edit
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.words.NoticeText
import com.roadwaffle.ferry.words.text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.NoticeKind
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.StandingState

object Channels {
    const val RUNNING = "running"

    fun make(context: Context) {
        fun channel(
            id: String,
            importance: Int,
            name: Int,
        ) = NotificationChannelCompat.Builder(id, importance).setName(context.getString(name)).build()
        val told =
            Told.entries.map {
                val loud = NotificationManagerCompat.IMPORTANCE_DEFAULT
                channel(it.channel, if (it.quiet) NotificationManagerCompat.IMPORTANCE_LOW else loud, it.title)
            }
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannelsCompat(
            told + channel(RUNNING, NotificationManagerCompat.IMPORTANCE_LOW, R.string.channel_running),
        )
        // What there was before each kind had its own (2027-01-01).
        listOf("attention", "finished").forEach(manager::deleteNotificationChannel)
    }
}

/**
 * Shows what the core has to say about runs nobody watched (SPEC §21.4). The
 * core hands each notice over once, ever; one that may not be shown is taken
 * all the same, for the sync's row says the same thing.
 */
class Notices(
    private val context: Context,
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
) {
    private val manager = NotificationManagerCompat.from(context)
    private val kept = context.getSharedPreferences("notices", Context.MODE_PRIVATE)
    private val delivering = Mutex()

    fun begin() {
        Channels.make(context)
        scope.launch {
            events.collect { event ->
                when (event) {
                    is Event.NoticesWaiting -> quietly { deliver() }
                    is Event.SyncRunFinished -> quietly { finished(event.syncId, event.runId, event.result) }
                    is Event.SyncsChanged, is Event.RepoChanged, is Event.VaultUnlocked -> quietly { withdrawSettled() }
                    else -> Unit
                }
            }
        }
    }

    suspend fun deliver() =
        delivering.withLock {
            // The core hands over so many at a time. Bounded all the same: a wake has other things to do.
            repeat(MOST_CALLS) {
                val notices = core.takeNotices(AT_ONCE)
                if (isAllowed(context)) {
                    for (notice in notices) {
                        val sync = notice.syncId
                        val refused = notice.connectionId?.takeIf { notice.kind == NoticeKind.NEEDS_SIGN_IN }
                        val repository = notice.repoId
                        val vault = notice.vaultId?.takeIf { notice.kind == NoticeKind.LOCKED_VAULT }
                        val to =
                            when {
                                repository != null -> Destination.Repository(repository)
                                refused != null -> Destination.Connection(refused)
                                vault != null -> Destination.Vault(vault)
                                sync == null -> Destination.Syncs
                                notice.kind == NoticeKind.NEEDS_APPROVAL -> Destination.Review(sync)
                                notice.kind == NoticeKind.CONFLICT -> Destination.Conflicts(sync)
                                else -> Destination.Sync(sync)
                            }
                        val told = Told.of(notice.kind, notice.detail)
                        post(notice.identifier, notice.text(context), to, sync, notice.kind, told, repository)
                    }
                }
                if (notices.size < AT_ONCE.toInt()) return@withLock
            }
        }

    /**
     * A run nobody watched left files undone. The core has no notice for that, so it is said here: once, when
     * it begins, and not again at every run until one has gone well.
     */
    private suspend fun finished(
        syncId: Long,
        runId: Long,
        result: RunResult,
    ) {
        val key = "problems.$syncId"
        if (result == RunResult.DONE) {
            kept.edit { remove(key) }
            withdraw(context, "run_problems.sync:$syncId")
        }
        withdrawSettled()
        if (result != RunResult.DONE_WITH_ISSUES || kept.getBoolean(key, false)) return
        val run = core.syncRun(runId)
        val unattended = run.trigger in listOf(RunTrigger.SCHEDULED, RunTrigger.ON_CHANGE, RunTrigger.AUTOMATION)
        val failed = run.counts.failed.toInt()
        val told = Told.FAILED
        if (!unattended || failed == 0 || !isAllowed(context) || !core.settingBool(told.setting)) return
        kept.edit { putBoolean(key, true) }
        val name =
            core
                .sync(syncId)
                .sync.settings.name
        val text =
            NoticeText(
                title = context.getString(R.string.notice_problems, name),
                body = context.resources.getQuantityString(R.plurals.notice_problems_body, failed, failed),
            )
        post("run_problems.sync:$syncId", text, Destination.Sync(syncId), syncId, NoticeKind.RUN_FAILED, told)
    }

    /** Takes back what is no longer true: an approval that was given, an overdue sync that has run. */
    private suspend fun withdrawSettled() {
        val shown = manager.activeNotifications.filter { it.tag != null }
        if (shown.isEmpty()) return
        val standings = core.syncStandings().associateBy { it.syncId }
        val repositories = core.repos().associateBy { it.id }
        // Zero for a notice that named no vault: that one goes when its sync has run.
        val locked = core.vaults().filter { !it.unlocked }.map { it.vault.id } + 0L
        for (notification in shown) {
            val extras = notification.notification.extras
            val standing = standings[extras.getLong(SYNC)]
            val stale =
                when (extras.getString(KIND)) {
                    NoticeKind.NEEDS_APPROVAL.name -> standing?.state != StandingState.NEEDS_APPROVAL
                    NoticeKind.OVERDUE.name -> standing?.overdue != true
                    NoticeKind.CONFLICT.name -> core.openConflictCount(extras.getLong(SYNC)) == 0uL
                    NoticeKind.LOCKED_VAULT.name -> extras.getLong(VAULT) !in locked
                    NoticeKind.REPO_ATTENTION.name -> repositories[extras.getLong(REPOSITORY)]?.attention == null
                    else -> standing == null && extras.getLong(SYNC) != 0L
                }
            if (stale) manager.cancel(notification.tag, ID)
        }
    }

    @SuppressLint("MissingPermission") // Every caller has asked isAllowed.
    private fun post(
        tag: String,
        text: NoticeText,
        to: Destination,
        syncId: Long?,
        kind: NoticeKind,
        told: Told,
        repositoryId: Long? = null,
    ) {
        val open = Destination.intent(context, to)
        val builder =
            NotificationCompat
                .Builder(context, told.channel)
                .setSmallIcon(if (kind == NoticeKind.RUN_FINISHED) R.drawable.ic_check else R.drawable.ic_warning)
                .setContentTitle(text.title)
                .setContentText(text.body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(text.body))
                .setContentIntent(open)
                .setAutoCancel(true)
                .addExtras(
                    Bundle().apply {
                        putLong(SYNC, syncId ?: 0L)
                        putLong(REPOSITORY, repositoryId ?: 0L)
                        putLong(VAULT, (to as? Destination.Vault)?.id ?: 0L)
                        putString(KIND, kind.name)
                    },
                )
        when (kind) {
            NoticeKind.OVERDUE -> {
                syncId?.let {
                    builder.addAction(
                        0,
                        context.getString(R.string.sync_now),
                        run(it, tag),
                    )
                }
            }

            NoticeKind.NEEDS_APPROVAL -> {
                builder.addAction(0, context.getString(R.string.sync_review_changes), open)
            }

            NoticeKind.CONFLICT -> {
                builder.addAction(0, context.getString(R.string.conflicts_look), open)
            }

            NoticeKind.LOCKED_VAULT -> {
                if (to is Destination.Vault) builder.addAction(0, context.getString(R.string.vault_unlock), open)
            }

            NoticeKind.RUN_FAILED, NoticeKind.NEEDS_SIGN_IN, NoticeKind.REPO_ATTENTION -> {
                builder.addAction(0, context.getString(R.string.key_open), open)
            }

            NoticeKind.RUN_FINISHED -> {}
        }
        manager.notify(tag, ID, builder.build())
    }

    private fun run(
        syncId: Long,
        tag: String,
    ) = PendingIntent.getBroadcast(
        context,
        syncId.toInt(),
        Intent(context, NoticeReceiver::class.java).putExtra(NoticeReceiver.SYNC, syncId).putExtra(
            NoticeReceiver.TAG,
            tag,
        ),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    companion object {
        private const val ID = 2
        private const val AT_ONCE = 20u
        private const val MOST_CALLS = 5
        private const val SYNC = "sync"
        private const val REPOSITORY = "repository"
        private const val VAULT = "vault"
        private const val KIND = "kind"

        /** Whether the person said yes to Android's question, which there is since Android 13. */
        fun isGranted(context: Context): Boolean =
            Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED

        fun isAllowed(context: Context): Boolean =
            isGranted(context) &&
                context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()

        fun withdraw(
            context: Context,
            tag: String?,
        ) {
            if (tag != null) NotificationManagerCompat.from(context).cancel(tag, ID)
        }
    }
}
