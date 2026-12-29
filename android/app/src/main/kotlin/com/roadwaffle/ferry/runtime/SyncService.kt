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
            ferry()?.core?.runningSyncs()?.forEach { it.cancel() }
            return START_NOT_STICKY
        }
        try {
            ServiceCompat.startForeground(this, ID, notification(null), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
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
            idle = if (runs.isEmpty()) idle + 1 else 0
            if (state != null && runs.isNotEmpty()) manager.notify(ID, notification(state))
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
        val stop =
            PendingIntent.getService(
                this,
                0,
                Intent(this, SyncService::class.java).setAction(STOP),
                PendingIntent.FLAG_IMMUTABLE,
            )
        val percent = run?.fraction?.let { (it * FULL).toInt() }
        return NotificationCompat
            .Builder(this, Channels.RUNNING)
            .setSmallIcon(R.drawable.ic_sync)
            .setContentTitle(title)
            .setContentText(
                if (run?.fraction == null) {
                    getString(R.string.sync_comparing)
                } else {
                    getString(R.string.sync_progress, run.done.toLong(), run.total.toLong())
                },
            ).setProgress(FULL, percent ?: 0, percent == null)
            .setContentIntent(Destination.intent(this, sync?.let { Destination.Sync(it) } ?: Destination.Syncs))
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
