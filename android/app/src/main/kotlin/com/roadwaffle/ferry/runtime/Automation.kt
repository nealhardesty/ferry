package com.roadwaffle.ferry.runtime

import android.content.Context
import android.content.Intent
import android.os.Environment
import androidx.core.content.edit
import androidx.work.WorkInfo
import androidx.work.WorkManager
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.sentence
import com.roadwaffle.ferry.words.waitingCode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DueReport
import uniffi.ferry_ffi.FavouritePlace
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RunCounts
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.SecretStore
import uniffi.ferry_ffi.VaultStatus
import java.io.File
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

    data class LockVault(
        val id: Long,
    ) : Ask

    /** Brings up Ferry's own screen for it, and never more: the person unlocks it. */
    data class UnlockVault(
        val id: Long,
    ) : Ask

    /** Shows a favorite folder, by its number. */
    data class OpenFolder(
        val favorite: Long,
    ) : Ask

    /** Copies files of the phone into a favorite folder. A name that is taken is asked about, as always. */
    data class Save(
        val favorite: Long,
        val paths: List<String>,
    ) : Ask

    companion object {
        const val PREFIX = "com.roadwaffle.ferry.action."
        const val SYNC = PREFIX + "SYNC"
        const val SYNC_DUE = PREFIX + "SYNC_DUE"
        const val STATUS = PREFIX + "STATUS"
        const val LOCK_VAULTS = PREFIX + "LOCK_VAULTS"
        const val LOCK_VAULT = PREFIX + "LOCK_VAULT"
        const val UNLOCK_VAULT = PREFIX + "UNLOCK_VAULT"
        const val OPEN_FOLDER = PREFIX + "OPEN_FOLDER"
        const val SAVE = PREFIX + "SAVE"

        /** `null` for what Ferry does not know, and for a request that does not say which. */
        fun of(
            action: String?,
            sync: Long?,
            vault: Long? = null,
            favorite: Long? = null,
            paths: List<String> = emptyList(),
        ): Ask? =
            when (action) {
                SYNC -> sync?.let(::Sync)
                SYNC_DUE -> EverythingDue
                STATUS -> Status(sync)
                LOCK_VAULTS -> LockVaults
                LOCK_VAULT -> vault?.let(::LockVault)
                UNLOCK_VAULT -> vault?.let(::UnlockVault)
                OPEN_FOLDER -> favorite?.let(::OpenFolder)
                SAVE -> favorite?.let { Save(it, paths) }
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
    /** When its schedule next asks for a run. */
    val nextRun: Long? = null,
    /** It says how a sync stands, and not how something that was asked for ended. */
    val isStanding: Boolean = false,
) {
    companion object {
        const val RAN = "ran"
        const val NOTHING = "nothing_to_do"
        const val WAITING = "waiting"
        const val NEEDS_APPROVAL = "needs_approval"
        const val FAILED = "failed"

        /** The screen is up, or a notification leads to it. What the person does there is not told. */
        const val SHOWN = "shown"
        const val TOLD = "told"

        /** Files are in Ferry's list of transfers. */
        const val TAKEN = "taken"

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

        fun ofStatus(status: SyncStatus): Answer = codeOf(status).copy(isStanding = true)

        private fun codeOf(status: SyncStatus): Answer =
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
 * one is heeded only while the person lets other apps use Ferry, and only with the key Ferry made when they
 * did. Nothing here deletes, answers a question or unlocks anything: a vault's screen is only brought up. A run
 * started this way is one with nobody there: every guard and every condition holds.
 */
internal class Automation(
    private val core: CoreInterface,
    private val syncs: Syncs,
    private val secrets: SecretStore,
    /** Starts a run that outlives the broadcast; whether it did, which it does not while the last one is at work. */
    private val begin: suspend (Long?, ReplyTo) -> Boolean,
    private val places: Places,
    /** Brings Ferry up there or says that it is wanted; the answer's word, or a code for why neither went. */
    private val show: (Destination) -> Answer = { Answer(Answer.TOLD) },
    private val save: suspend (List<File>, FavouritePlace) -> Unit = { _, _ -> },
    /** Where files other apps name may be. */
    private val roots: () -> List<File> = { emptyList() },
    private val remember: (LastAsk) -> Unit = {},
    last: LastAsk? = null,
) {
    private val mutableLast = MutableStateFlow(last)
    val last: StateFlow<LastAsk?> = mutableLast.asStateFlow()

    suspend fun isAllowed(): Boolean = core.settingText(ALLOW) == ON

    suspend fun allow(on: Boolean) {
        // The key first: allowed without one, nothing could be asked.
        if (on) key()
        core.setSettingText(ALLOW, if (on) ON else OFF)
    }

    /**
     * Through 0.13 the switch was for starting syncs and no more. Who allowed that has not allowed what there is now:
     * it counts for nothing, and its key is gone, so that an app which has it is refused even once this is on.
     */
    suspend fun forgetNarrower() {
        if (secrets.get(NARROWER_KEY) != null) secrets.delete(NARROWER_KEY)
        if (core.settingBool(NARROWER)) core.resetSetting(NARROWER)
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
        show: (Destination) -> Answer = this.show,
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
                is Ask.LockVault -> lock(ask.id)
                is Ask.UnlockVault -> unlock(ask.id, show)
                is Ask.OpenFolder -> show(Destination.Favorite(favorite(ask.favorite).id))
                is Ask.Save -> save(ask)
            }
        } catch (_: FerryException.NotFound) {
            Answer(Answer.FAILED, "sync.unknown")
        } catch (unwanted: Unwanted) {
            Answer(Answer.FAILED, unwanted.code)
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

    private suspend fun lock(vault: Long): Answer {
        known(vault)
        return if (core.lockVault(vault)) Answer(Answer.RAN, null, mapOf("vaults" to 1)) else Answer(Answer.NOTHING)
    }

    private suspend fun unlock(
        vault: Long,
        show: (Destination) -> Answer,
    ): Answer = if (known(vault).unlocked) Answer(Answer.NOTHING) else show(Destination.Vault(vault, byApp = true))

    private suspend fun known(vault: Long): VaultStatus {
        // Woken for this alone, Ferry has yet to read its places, and the notification gives the vault's name.
        places.state.first { it.loaded }
        return core.vaults().firstOrNull { it.vault.id == vault } ?: throw Unwanted("vault.unknown")
    }

    private suspend fun favorite(id: Long): FavouritePlace =
        places.state
            .first { it.loaded }
            .askable
            .firstOrNull { it.id == id } ?: throw Unwanted("favorite.unknown")

    private suspend fun save(ask: Ask.Save): Answer {
        val to = favorite(ask.favorite)
        val now = places.state.value
        if (to.locationId in now.away) throw Unwanted("favorite.away")
        if (!now.storageAllowed) throw Unwanted("files.not_allowed")
        val files = askedFiles(ask.paths, roots() + now.volumes.map { it.root })
        save(files, to)
        return Answer(Answer.TAKEN, null, mapOf("files" to files.size))
    }

    private suspend fun status(sync: Long?): Answer {
        val now = syncs.state.first { it.loaded }
        if (sync == null) {
            val each = now.syncs.map { Answer.ofStatus(now.status(it)).outcome }
            val numbers = each.groupingBy { it }.eachCount() + ("syncs" to each.size)
            return Answer(Answer.RAN, null, numbers)
        }
        val one = core.sync(sync)
        return Answer.ofStatus(now.status(one)).copy(
            lastRun = one.lastRun?.endedMs,
            nextRun = now.standings[sync]?.nextRunMs?.takeIf { it > System.currentTimeMillis() },
        )
    }

    private fun note(taken: Boolean) {
        val now = LastAsk(System.currentTimeMillis(), taken)
        mutableLast.value = now
        remember(now)
        core.logNote("automation", if (taken) "a request was taken" else "a request without the right key was refused")
    }

    companion object {
        const val ALLOW = "app.automation.use_ferry"
        private const val ON = "on"
        private const val OFF = "off"
        private const val KEY = "app.automation.use_ferry_key"
        internal const val NARROWER = "automation.allow_other_apps"
        internal const val NARROWER_KEY = "app.automation.key"
        private const val KEY_BYTES = 16

        const val RESULT = Ask.PREFIX + "RESULT"

        fun on(
            context: Context,
            core: CoreInterface,
            syncs: Syncs,
            secrets: SecretStore,
            places: Places,
            transfers: Transfers,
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
                places = places,
                show = { AskedNotice.tell(context, it, places.state.value) },
                save = { files, to ->
                    transfers.bringIn(files, to.locationId, to.path)
                    CarryWorker.begin(context)
                },
                roots = { listOf(Environment.getExternalStorageDirectory()) },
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
            answer.nextRun?.let { intent.putExtra("next_run", it) }
            answer.sentence(context)?.let { intent.putExtra("summary", it) }
            answer.numbers.forEach { (name, number) -> intent.putExtra(name, number) }
            context.sendBroadcast(intent)
        }
    }
}
