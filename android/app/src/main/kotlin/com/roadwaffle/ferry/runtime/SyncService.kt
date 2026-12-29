package com.roadwaffle.ferry.runtime

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.roadwaffle.ferry.FerryApplication
import com.roadwaffle.ferry.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.TransferRecord

/**
 * Keeps Ferry working while a sync runs and nobody is looking, with a
 * notification that says how far it is and can stop it (SPEC §20.3). It runs
 * nothing itself: runs belong to the core.
 */
class SyncService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var following: Job? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        if (intent?.action == STOP) {
            ferry()?.let { ferry ->
                ferry.core.runningSyncs().forEach { it.cancel() }
                ferry.repositories.stopAll()
                ferry.transfers.state.value.active
                    .forEach { ferry.transfers.stop(it.id) }
            }
            return START_NOT_STICKY
        }
        try {
            ServiceCompat.startForeground(
                this,
                ID,
                notification(null as SyncsState?),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
            isHolding = true
        } catch (_: IllegalStateException) {
            // Today's six hours are used up (Android 15). The run stops before the job's own limit instead.
            isHolding = false
            stopSelf()
            return START_NOT_STICKY
        }
        if (following?.isActive != true) following = scope.launch { follow() }
        return START_NOT_STICKY
    }

    /** Shows the progress, and leaves when nothing has run for a moment. */
    private suspend fun follow() {
        val manager = getSystemService(android.app.NotificationManager::class.java)
        var idle = 0
        while (idle < IDLE_LOOKS) {
            delay(LOOK_MS)
            val ferry = ferry()
            val state = ferry?.syncs?.state?.value
            val runs = ferry?.core?.runningSyncs().orEmpty()
            val copies =
                ferry
                    ?.transfers
                    ?.state
                    ?.value
                    ?.active
                    .orEmpty()
            val repositories = ferry?.repositories?.state?.value
            val clones = repositories?.cloning != null
            val works = clones || repositories?.working.orEmpty().isNotEmpty()
            idle = if (runs.isEmpty() && copies.isEmpty() && !works) idle + 1 else 0
            if (runs.isEmpty() && copies.isEmpty() && works) {
                manager.notify(ID, notification(repositories))
            } else if (runs.isEmpty() && copies.isNotEmpty()) {
                manager.notify(ID, notification(copies.first()))
            } else if (state != null && runs.isNotEmpty()) {
                manager.notify(ID, notification(state))
            }
        }
        isHolding = false
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun ferry() = ((application as FerryApplication).runtime.state.value as? CoreState.Ready)?.ferry

    private fun notification(state: SyncsState?): Notification {
        val running =
            state
                ?.live
                ?.entries
                ?.toList()
                .orEmpty()
        val (sync, run) = running.firstOrNull()?.toPair() ?: (null to null)
        val name =
            sync?.let {
                state
                    ?.sync(it)
                    ?.sync
                    ?.settings
                    ?.name
            }
        val title =
            when {
                running.size > 1 -> getString(R.string.strip_many, running.size)
                name != null -> getString(R.string.strip_syncing, name)
                else -> getString(R.string.notice_syncing)
            }
        val words =
            if (run?.fraction == null) {
                getString(R.string.sync_comparing)
            } else {
                getString(R.string.sync_progress, run.done.toLong(), run.total.toLong())
            }
        val to = sync?.let { Destination.Sync(it) } ?: Destination.Syncs
        return notification(title, words, run?.fraction, to)
    }

    private fun notification(state: RepositoriesState?): Notification {
        val progress = state?.cloning?.progress
        val total = progress?.total?.takeIf { it > 0uL }
        val one = state?.working?.firstOrNull()
        return notification(
            title =
                getString(if (state?.cloning != null) R.string.git_cloning_notice else R.string.git_syncing_notice),
            words = "",
            fraction = total?.let { (progress.done.toDouble() / it.toDouble()).toFloat() },
            // A clone has no screen of its own yet: Ferry opens where it was.
            to = one?.let { Destination.Repository(it) } ?: Destination.Syncs,
        )
    }

    private fun notification(job: TransferRecord): Notification {
        val total = job.bytesTotal?.takeIf { it > 0u }
        return notification(
            // A count and not a name: the file may be in a vault (SPEC §21.4).
            title = getString(R.string.notice_copying),
            words =
                job.filesTotal
                    ?.let { getString(R.string.sync_progress, job.filesDone.toLong(), it.toLong()) }
                    .orEmpty(),
            fraction = total?.let { (job.bytesDone.toDouble() / it.toDouble()).toFloat() },
            to = Destination.Transfers,
        )
    }

    private fun notification(
        title: String,
        words: String,
        fraction: Float?,
        to: Destination,
    ): Notification {
        val stop =
            PendingIntent.getService(
                this,
                0,
                Intent(this, SyncService::class.java).setAction(STOP),
                PendingIntent.FLAG_IMMUTABLE,
            )
        val percent = fraction?.let { (it * FULL).toInt() }
        return NotificationCompat
            .Builder(this, Channels.RUNNING)
            .setSmallIcon(R.drawable.ic_sync)
            .setContentTitle(title)
            .setContentText(words)
            .setProgress(FULL, percent ?: 0, percent == null)
            .setContentIntent(Destination.intent(this, to))
            .addAction(R.drawable.ic_stop, getString(R.string.stop), stop)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .build()
    }

    /** Android 15 allows six hours a day and gives a few seconds' warning. */
    override fun onTimeout(
        startId: Int,
        fgsType: Int,
    ) {
        ferry()?.background?.stopAtSafePoint()
        isHolding = false
        stopSelf()
    }

    override fun onDestroy() {
        isHolding = false
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        /** Whether the process stays for as long as a run needs. */
        @Volatile var isHolding = false
            private set

        private const val STOP = "com.roadwaffle.ferry.STOP"
        private const val ID = 1
        private const val FULL = 100
        private const val LOOK_MS = 1_000L
        private const val IDLE_LOOKS = 3

        /** Starts the service where Android allows it: with Ferry on screen, or exempt from battery optimisation. */
        fun hold(context: Context) {
            if (isHolding) return
            try {
                ContextCompat.startForegroundService(context, Intent(context, SyncService::class.java))
            } catch (_: IllegalStateException) {
                // Not allowed now. The run has the job's few minutes, and the next one goes on from there.
            }
        }
    }
}
