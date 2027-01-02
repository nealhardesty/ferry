package com.roadwaffle.ferry.runtime

import android.content.Context
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.provider.MediaStore
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.workDataOf
import com.roadwaffle.ferry.words.asFerry
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DueReport
import uniffi.ferry_ffi.DueRequest
import uniffi.ferry_ffi.RepoAutoSync
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.WakeKind
import java.time.Duration
import java.util.concurrent.atomic.AtomicInteger

/** One thing Android was asked to start Ferry for, and not before when. */
data class NextWake(
    val source: WakeSource,
    val atMs: Long?,
)

/**
 * Sync with Ferry closed (SPEC §20.3). The core decides what is due, what must
 * wait and when to look again; this asks Android for the time and gives it to
 * the core. Every way of being started ends in [wake].
 */
class Background(
    private val context: Context,
    private val core: CoreInterface,
    private val scope: CoroutineScope,
    private val syncs: Syncs,
    private val transfers: Transfers,
    private val repositories: Repositories,
    private val device: DeviceMonitor,
    private val changes: ChangeWatcher,
    private val notices: Notices,
    val log: WakeLog,
    private val vaults: OpenedVaults,
) {
    private val work get() = WorkManager.getInstance(context)
    private val asks = Channel<Unit>(Channel.CONFLATED)
    private val wakes = AtomicInteger()

    /** What Android was asked for last: when, and whether to tell of changes. */
    private var asked: Pair<WakePlan, Boolean>? = null

    @OptIn(FlowPreview::class)
    fun begin() {
        Visibility.whenLeft = ::left
        changes.begin { now(context) }
        scope.launch {
            // A run begun by hand goes on when the person leaves.
            syncs.state.map { it.live.isNotEmpty() }.distinctUntilChanged().collect { running ->
                if (running && Visibility.isVisible) SyncService.hold(context)
            }
        }
        scope.launch {
            transfers.state.map { it.active.isNotEmpty() }.distinctUntilChanged().collect { running ->
                if (running && Visibility.isVisible) SyncService.hold(context)
            }
        }
        scope.launch {
            repositories.state
                .map { it.cloning != null || it.syncing.isNotEmpty() }
                .distinctUntilChanged()
                .collect { running -> if (running && Visibility.isVisible) SyncService.hold(context) }
        }
        scope.launch {
            repositories.state
                .map { state -> state.all.map { Triple(it.id, it.autoSync, it.lastSyncMs) } }
                .distinctUntilChanged()
                .collect { asks.trySend(Unit) }
        }
        scope.launch {
            // Whatever changes a sync, or ends a run, may change when the next one is.
            syncs.state
                .map { it.syncs to it.standings }
                .distinctUntilChanged()
                .collect { asks.trySend(Unit) }
        }
        scope.launch {
            asks.receiveAsFlow().debounce(SETTLE_MS).collect {
                // The last wake under way asks for the next one itself.
                if (wakes.get() == 0) quietly { arrange(null) }
            }
        }
    }

    /** [work], and a line of it in Background Activity: begun before it begins, since it may never end. */
    suspend fun wake(
        name: String,
        syncId: Long?,
        kind: WakeKind = WakeKind.BACKGROUND_PROCESSING,
    ): DueReport {
        val source = WakeSource.of(name)
        val entry = log.begin(source, WakeEntry.Device.of(device.read()))
        var held = false

        fun end(how: (WakeEntry) -> WakeEntry) {
            val ended = System.currentTimeMillis()
            log
                .change(
                    entry.id,
                ) { how(it).copy(endedMs = ended, held = held) }
                ?.let { core.logNote("background", it.note()) }
        }

        try {
            val report = run(name, syncId, kind) { held = true }
            val names =
                syncs.state.value.syncs
                    .associate { it.sync.id to it.sync.settings.name }
            end { it.with(report, names) }
            return report
        } catch (error: Throwable) {
            end { it.copy(failure = error.asFerry().detail().code) }
            throw error
        }
    }

    /**
     * One wake: runs what is due and stays until every run has ended. Goes on until the work is
     * done while [SyncService] holds the process, and otherwise stops before Android would stop it.
     */
    private suspend fun run(
        name: String,
        syncId: Long?,
        kind: WakeKind,
        onHeld: () -> Unit,
    ): DueReport {
        wakes.incrementAndGet()
        var arranged = false
        try {
            device.reportNow()
            // On change: what other apps did while nobody was looking. The core waits for quiet, then runs it.
            changes.lookAndWait()?.let { delay(it) }
            val request =
                DueRequest(
                    wake = kind,
                    deadlineMs = null,
                    syncId = syncId,
                    inBackground = !Visibility.isVisible,
                )
            val due = core.dueReport(request)
            // A repository that is owed a sync is not in the list of what waits, only in the time of the next wake.
            val now = System.currentTimeMillis()
            val starts =
                syncId != null || kind == WakeKind.AUTOMATION || due.waiting.any { it.reason == "due" } ||
                    due.nextWakeMs?.let { it <= now } == true
            if (starts) SyncService.hold(context)
            val run = core.runDueUntil(request)
            val limit =
                scope.launch {
                    delay(WITHOUT_SERVICE_MS)
                    if (!SyncService.isHolding) {
                        run.expire()
                        stopAtSafePoint()
                    }
                }
            val report = run.wait()
            // Runs the core began by itself, after a change, end with the process too.
            core.runningSyncs().forEach { quietly { it.wait() } }
            // So do a repository's, for which the core has nothing to wait on.
            while (repositories.anyRunning()) {
                SyncService.hold(context)
                delay(LOOK_MS)
            }
            limit.cancel()
            // This process may stand still from here on, with the keys of a vault in it.
            vaults.lockUnused()
            if (SyncService.isHolding) onHeld()
            notices.deliver()
            if (wakes.decrementAndGet() == 0) quietly { arrange(name) }
            arranged = true
            return report
        } finally {
            if (!arranged) wakes.decrementAndGet()
        }
    }

    /** Nobody looks at Ferry any more: what the core waits to run needs a process that stays. */
    private fun left() {
        if (changes.isOwed) now(context)
    }

    /** Android takes the time away: every run stops between files, and the next one goes on from there (SPEC §7, P4). */
    fun stopAtSafePoint() {
        core.runningSyncs().forEach { it.expire() }
        repositories.stopAll()
    }

    /** Asks Android for the next wake. [from]: the piece of work this is called in, which must not be replaced. */
    private suspend fun arrange(from: String?) {
        val all = core.syncs().associateBy { it.sync.id }
        val automatic = core.repos().filter { it.isAutomatic }
        val any =
            automatic.isNotEmpty() ||
                core.syncStandings().any { it.runsInBackground && all[it.syncId]?.sync?.settings?.enabled == true }
        val report = core.dueReport(DueRequest(WakeKind.BACKGROUND_PROCESSING, null, null, inBackground = true))
        val plan = WakePlan.of(report, any)
        val watches =
            changes.canWatch() &&
                (
                    automatic.any { it.autoSync is RepoAutoSync.OnChange } ||
                        all.values.any { sync ->
                            sync.sync.settings.enabled &&
                                sync.sync.settings.triggers
                                    .any { it is SyncTrigger.OnChange }
                        }
                )
        if (from == null && asked == plan to watches) return
        asked = plan to watches
        if (!any) {
            NAMES.forEach { if (it != from) work.cancelUniqueWork(it) }
            return
        }
        work.enqueueUniquePeriodicWork(
            REGULAR,
            ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<SyncWorker>(Duration.ofMinutes(EVERY_MINUTES))
                .setInputData(workDataOf(SyncWorker.NAME to REGULAR))
                .build(),
        )
        val now = System.currentTimeMillis()
        once(NEXT, from, plan.delay(now), Constraints.NONE)
        once(NETWORK, from, WAIT_MS.takeIf { plan.onNetwork }, Constraints(requiredNetworkType = NetworkType.CONNECTED))
        once(WIFI, from, WAIT_MS.takeIf { plan.onWifi }, onWifi)
        once(POWER, from, WAIT_MS.takeIf { plan.onPower }, Constraints(requiresCharging = true))
        if (watches) changes.startWatching()
        // While many files are written, Android starts this again the moment it is asked for (SPEC §27, 2026-12-29).
        val rest = if (from == CHANGED) REST_MS else 0L
        once(CHANGED, from, rest.takeIf { watches }, onChange)
    }

    /** What a wake does, now and by hand. It goes on when whoever asked has left. */
    suspend fun test(): DueReport = scope.async { wake(TEST, null) }.await()

    /** What Android holds for later, as it says itself. */
    suspend fun asks(): List<NextWake> =
        NAMES.mapNotNull { name ->
            val info =
                work.getWorkInfosForUniqueWorkFlow(name).first().firstOrNull { it.state == WorkInfo.State.ENQUEUED }
            info?.let { NextWake(WakeSource.of(name), it.nextScheduleTimeMillis.takeIf { at -> at != Long.MAX_VALUE }) }
        }

    private fun once(
        name: String,
        from: String?,
        delay: Long?,
        constraints: Constraints,
    ) {
        if (delay == null) {
            if (name != from) work.cancelUniqueWork(name)
            return
        }
        val request =
            OneTimeWorkRequestBuilder<SyncWorker>()
                .setInitialDelay(Duration.ofMillis(delay))
                .setConstraints(constraints)
                .setInputData(workDataOf(SyncWorker.NAME to name))
                .build()
        // Replacing the work this runs in would stop it, so the next is put behind it.
        val policy = if (name == from) ExistingWorkPolicy.APPEND_OR_REPLACE else ExistingWorkPolicy.REPLACE
        work.enqueueUniqueWork(name, policy, request)
    }

    companion object {
        /** Waits this long before asking, so that ten changes at once ask one time. */
        private const val SETTLE_MS = 1_000L

        /** Android stops a job after ten minutes; Ferry stops itself before that. */
        private const val WITHOUT_SERVICE_MS = 9 * 60_000L

        /** A condition that Android calls met and the core does not is then looked at every five minutes, not for ever. */
        private const val WAIT_MS = 5 * 60_000L
        private const val EVERY_MINUTES = 15L

        /** Between two looks at whether a repository is still at work. */
        private const val LOOK_MS = 1_000L
        private const val REST_MS = 30_000L
        private const val CHANGE_QUIET_S = 10L
        private const val CHANGE_LATEST_S = 120L

        const val REGULAR = "ferry.regular"
        const val NEXT = "ferry.next"
        const val NETWORK = "ferry.network"
        const val WIFI = "ferry.wifi"
        const val POWER = "ferry.power"
        const val CHANGED = "ferry.changed"
        const val ASKED = "ferry.asked"
        const val TEST = "ferry.test"
        const val AUTOMATION = "ferry.automation"
        private val NAMES = listOf(REGULAR, NEXT, NETWORK, WIFI, POWER, CHANGED)

        private val onWifi =
            Constraints
                .Builder()
                .setRequiredNetworkRequest(
                    NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build(),
                    NetworkType.UNMETERED,
                ).build()

        private val onChange =
            Constraints
                .Builder()
                .addContentUriTrigger(MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL), true)
                .setTriggerContentUpdateDelay(Duration.ofSeconds(CHANGE_QUIET_S))
                .setTriggerContentMaxDelay(Duration.ofSeconds(CHANGE_LATEST_S))
                .build()

        /** A wake now: after a restart, an update, a new clock, or a notification's Sync Now. */
        fun now(
            context: Context,
            syncId: Long? = null,
        ) {
            val name = if (syncId == null) ASKED else "$ASKED.$syncId"
            val request =
                OneTimeWorkRequestBuilder<SyncWorker>()
                    .setInputData(workDataOf(SyncWorker.NAME to name, SyncWorker.SYNC to (syncId ?: 0L)))
                    .build()
            WorkManager.getInstance(context).enqueueUniqueWork(name, ExistingWorkPolicy.KEEP, request)
        }

        /** What another app asked for: one sync, or everything that is due. Each has one piece of work at a time. */
        internal fun automationName(syncId: Long?) = "$AUTOMATION.${syncId ?: "due"}"

        internal fun asked(
            context: Context,
            syncId: Long?,
            reply: ReplyTo,
        ) {
            val name = automationName(syncId)
            val data =
                workDataOf(
                    SyncWorker.NAME to name,
                    SyncWorker.SYNC to (syncId ?: 0L),
                    SyncWorker.BY_APP to true,
                    SyncWorker.REPLY_TO to reply.app,
                    SyncWorker.REQUEST to reply.request,
                )
            val request = OneTimeWorkRequestBuilder<SyncWorker>().setInputData(data).build()
            WorkManager.getInstance(context).enqueueUniqueWork(name, ExistingWorkPolicy.KEEP, request)
        }
    }
}
