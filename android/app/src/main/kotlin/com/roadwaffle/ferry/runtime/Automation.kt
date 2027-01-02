package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.Intent
import androidx.core.content.edit
import androidx.work.WorkInfo
import androidx.work.WorkManager
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.waitingCode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DueReport
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.SecretStore
import java.security.MessageDigest
import java.security.SecureRandom

/** What another app can ask of Ferry (SPEC §21.2, `docs/guides/automation-android.md`). There is nothing else. */
internal sealed interface Ask {
    data class Sync(
        val id: Long,
    ) : Ask

    data object EverythingDue : Ask

    /** How one sync stands, or all of them. */
    data class Status(
        val id: Long?,
    ) : Ask

    data object LockVaults : Ask

    companion object {
        const val PREFIX = "com.roadwaffle.ferry.action."
        const val SYNC = PREFIX + "SYNC"
        const val SYNC_DUE = PREFIX + "SYNC_DUE"
        const val STATUS = PREFIX + "STATUS"
        const val LOCK_VAULTS = PREFIX + "LOCK_VAULTS"

        /** `null` for what Ferry does not know, and for a sync without a number. */
        fun of(
            action: String?,
            sync: Long?,
        ): Ask? =
            when (action) {
                SYNC -> sync?.let(::Sync)
                SYNC_DUE -> EverythingDue
                STATUS -> Status(sync)
                LOCK_VAULTS -> LockVaults
                else -> null
            }
    }
}

/** Who is told how it ended, and the word they gave to know it by. */
internal data class ReplyTo(
    val app: String?,
    val request: String?,
)

/**
 * How a request ended: codes and numbers, which another app can branch on. Never a name, neither of a sync nor
 * of a file: what Ferry sends leaves Ferry, and App Lock with it.
 */
internal data class Answer(
    val outcome: String,
    val reason: String? = null,
    val numbers: Map<String, Int> = emptyMap(),
    /** When the sync last ended, in milliseconds since 1970. */
    val lastRun: Long? = null,
) {
    companion object {
        const val RAN = "ran"
        const val NOTHING = "nothing_to_do"
        const val WAITING = "waiting"
        const val NEEDS_APPROVAL = "needs_approval"
        const val FAILED = "failed"

        fun failed(error: Exception) = Answer(FAILED, (error as? FerryException)?.detail()?.code ?: "internal")

        /** One sync that was asked for by its number. */
        fun ofSync(report: DueReport): Answer {
            val ran = report.ran.firstOrNull()
            if (ran == null) {
                val reason = report.waiting.firstOrNull()?.reason ?: return Answer(NOTHING)
                return Answer(if (reason == NEEDS_APPROVAL) NEEDS_APPROVAL else WAITING, waitingCode(reason))
            }
            val numbers = ran.counts.numbers()
            return when {
                ran.needsApproval || ran.result == RunResult.STOPPED_BY_GUARD -> {
                    Answer(NEEDS_APPROVAL, null, numbers)
                }

                ran.result == RunResult.WAITING -> {
                    Answer(WAITING, waitingCode(ran.detail).ifEmpty { null }, numbers)
                }

                ran.result == RunResult.FAILED -> {
                    Answer(FAILED, ran.errorCode, numbers)
                }

                ran.cutOff || ran.result == null -> {
                    Answer(WAITING, "out_of_time", numbers)
                }

                else -> {
                    Answer(if (numbers.values.all { it == 0 }) NOTHING else RAN, null, numbers)
                }
            }
        }

        /** Everything that was due: how many went which way, and the word for what most needs a look. */
        fun ofDue(report: DueReport): Answer {
            val each = report.ran.map { ofSync(report.copy(ran = listOf(it))) }
            val waits = report.waiting.filter { it.reason != "due" }
            val asks = waits.count { it.reason == NEEDS_APPROVAL }

            fun count(outcome: String) = each.count { it.outcome == outcome }
            val numbers =
                mapOf(
                    "ran" to count(RAN) + count(NOTHING),
                    "waiting" to count(WAITING) + waits.size - asks,
                    "needs_approval" to count(NEEDS_APPROVAL) + asks,
                    "failed" to count(FAILED),
                )
            val outcome =
                listOf(FAILED, NEEDS_APPROVAL, RAN, WAITING).firstOrNull { numbers.getValue(it) > 0 } ?: NOTHING
            return Answer(outcome, null, numbers)
        }

        private fun RunCounts.numbers() =
            mapOf(
                "files" to (filesToTarget + filesToHub + trashed + renamed).small(),
                "conflicts" to conflicts.small(),
                "problems" to (failed + skipped).small(),
            )

        private fun ULong.small() = coerceAtMost(Int.MAX_VALUE.toULong()).toInt()

        fun ofStatus(status: SyncStatus): Answer =
            when (status) {
                SyncStatus.Off -> Answer("off")
                is SyncStatus.Moving -> Answer(WAITING, "moving")
                SyncStatus.Syncing -> Answer("syncing")
                SyncStatus.NeedsApproval -> Answer(NEEDS_APPROVAL)
                is SyncStatus.Waiting -> Answer(WAITING, waitingCode(status.detail).ifEmpty { null })
                is SyncStatus.Overdue -> Answer("overdue", waitingCode(status.waitingFor).ifEmpty { null })
                SyncStatus.Due -> Answer("due")
                is SyncStatus.Failed -> Answer(FAILED, status.code)
                SyncStatus.Stopped -> Answer("stopped")
                SyncStatus.Problems -> Answer("problems")
                SyncStatus.UpToDate -> Answer("up_to_date")
                SyncStatus.NotRunYet -> Answer("not_run")
            }
    }
}

/** The last time an app asked, for the page in Settings: what became of it, and when. */
internal data class LastAsk(
    val at: Long,
    val taken: Boolean,
)

/**
 * What other apps may ask, and whether they may (SPEC §21.2). Any app on the phone can send Ferry a request, so
 * one is heeded only while the person lets other apps start syncs, and only with the key Ferry made when they
 * did. Nothing here deletes, answers a question or opens anything. A run started this way is one with nobody
 * there: every guard and every condition holds.
 */
internal class Automation(
    private val core: CoreInterface,
    private val syncs: Syncs,
    private val secrets: SecretStore,
    /** Starts a run that outlives the broadcast; whether it did, which it does not while the last one is at work. */
    private val begin: suspend (Long?, ReplyTo) -> Boolean,
    private val remember: (LastAsk) -> Unit = {},
    last: LastAsk? = null,
) {
    private val mutableLast = MutableStateFlow(last)
    val last: StateFlow<LastAsk?> = mutableLast.asStateFlow()

    suspend fun isAllowed(): Boolean = core.settingBool(ALLOW)

    suspend fun allow(on: Boolean) {
        // The key first: allowed without one, nothing could be asked.
        if (on) key()
        core.setSettingBool(ALLOW, on)
    }

    suspend fun key(): String = secrets.get(KEY) ?: newKey()

    /** Whatever used the key before is refused from now on. */
    suspend fun newKey(): String {
        val key = ByteArray(KEY_BYTES).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        secrets.set(KEY, key)
        return key
    }

    /**
     * Takes a request. An answer comes back at once, unless the work only begins: then it follows. One that is
     * refused gets none, so that an app learns nothing by trying.
     */
    suspend fun take(
        ask: Ask?,
        given: String?,
        reply: ReplyTo,
    ): Answer? {
        if (!isAllowed()) return null
        val mine = secrets.get(KEY)
        val fits = mine != null && given != null && MessageDigest.isEqual(mine.toByteArray(), given.toByteArray())
        note(fits)
        if (!fits) return null
        return try {
            when (ask) {
                null -> Answer(Answer.FAILED, "request.unknown")
                is Ask.Sync -> run(ask.id, reply)
                Ask.EverythingDue -> run(null, reply)
                is Ask.Status -> status(ask.id)
                Ask.LockVaults -> Answer(Answer.RAN, null, mapOf("vaults" to core.lockAllVaults().toInt()))
            }
        } catch (_: FerryException.NotFound) {
            Answer(Answer.FAILED, "sync.unknown")
        } catch (error: FerryException) {
            Answer.failed(error)
        }
    }

    private suspend fun run(
        sync: Long?,
        reply: ReplyTo,
    ): Answer? {
        if (sync != null && syncs.state.value.status(core.sync(sync)) is SyncStatus.Moving) {
            return Answer(Answer.WAITING, "moving")
        }
        if (sync != null &&
            !core
                .sync(sync)
                .sync.settings.enabled
        ) {
            return Answer(Answer.FAILED, "sync.sync_disabled")
        }
        return if (begin(sync, reply)) null else Answer(Answer.WAITING, "running")
    }

    private suspend fun status(sync: Long?): Answer {
        val now = syncs.state.first { it.loaded }
        if (sync == null) {
            val each = now.syncs.map { Answer.ofStatus(now.status(it)).outcome }
            val numbers = each.groupingBy { it }.eachCount() + ("syncs" to each.size)
            return Answer(Answer.RAN, null, numbers)
        }
        val one = core.sync(sync)
        return Answer.ofStatus(now.status(one)).copy(lastRun = one.lastRun?.endedMs)
    }

    private fun note(taken: Boolean) {
        val now = LastAsk(System.currentTimeMillis(), taken)
        mutableLast.value = now
        remember(now)
        core.logNote("automation", if (taken) "a request was taken" else "a request without the right key was refused")
    }

    companion object {
        const val ALLOW = "automation.allow_other_apps"
        private const val KEY = "app.automation.key"
        private const val KEY_BYTES = 16

        const val RESULT = Ask.PREFIX + "RESULT"

        fun on(
            context: Context,
            core: CoreInterface,
            syncs: Syncs,
            secrets: SecretStore,
        ): Automation {
            val kept = context.getSharedPreferences("automation", Context.MODE_PRIVATE)
            return Automation(
                core,
                syncs,
                secrets,
                begin = { sync, reply ->
                    withContext(Dispatchers.IO) {
                        val name = Background.automationName(sync)
                        val before = WorkManager.getInstance(context).getWorkInfosForUniqueWork(name).get()
                        if (before.any { !it.state.isFinished && it.state != WorkInfo.State.BLOCKED }) {
                            false
                        } else {
                            Background.asked(context, sync, reply)
                            true
                        }
                    }
                },
                remember = {
                    kept.edit {
                        putLong("at", it.at)
                        putBoolean("taken", it.taken)
                    }
                },
                last = kept.getLong("at", 0L).takeIf { it > 0 }?.let { LastAsk(it, kept.getBoolean("taken", false)) },
            )
        }

        /** Tells the app that asked, and only that one. */
        fun answer(
            context: Context,
            to: ReplyTo,
            sync: Long?,
            answer: Answer,
        ) {
            val app = to.app?.takeIf { it.isNotBlank() } ?: return
            val intent = Intent(RESULT).setPackage(app).putExtra("outcome", answer.outcome)
            to.request?.let { intent.putExtra("request", it) }
            sync?.let { intent.putExtra("sync", it) }
            answer.reason?.let { intent.putExtra("reason", it) }
            answer.lastRun?.let { intent.putExtra("last_run", it) }
            answer.numbers.forEach { (name, number) -> intent.putExtra(name, number) }
            context.sendBroadcast(intent)
        }
    }
}
