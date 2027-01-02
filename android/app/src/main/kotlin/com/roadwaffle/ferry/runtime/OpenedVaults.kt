package com.roadwaffle.ferry.runtime

import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.LockReason
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.VaultStatus
import java.util.concurrent.ConcurrentHashMap

/**
 * Which vaults a person opened. The core opens one by itself for a sync, with the password that is kept for that, and
 * leaves it open. A kept password opens a vault for a person only by a finger or a face (SPEC §10.5), so such a vault
 * counts as locked everywhere a person looks ([GuardedCore]), and is locked as soon as nothing uses it any more.
 * Nothing of this is written down: after a new start of Ferry, nobody has opened anything.
 */
class OpenedVaults(
    private val live: CoreInterface,
    private val scope: CoroutineScope,
    /** Copies, moves and deletes that are not over. */
    private val transfers: () -> List<TransferRecord> = { emptyList() },
    private val now: () -> Long = SystemClock::elapsedRealtime,
    /** Tells the screens. */
    private val tell: (Event) -> Unit,
) {
    private class Opening(
        /** Without use for so long it locks; 0 is never. */
        val lockAfterMs: Long,
        var usedAt: Long,
    )

    /** Guards what follows, and keeps a vault from being locked between a person's password and the opening. */
    private val turn = Any()
    private val opened = mutableMapOf<Long, Opening>()

    /** Those that are open in the core and that nobody opened. */
    private val byThemselves = mutableSetOf<Long>()

    /** How many are being opened by a person now, and which the core said were opened meanwhile. */
    private var opening = 0
    private val heardMeanwhile = mutableSetOf<Long>()

    /** Opened by a person, and the core's own word of it is still to come. */
    private val expected = mutableSetOf<Long>()

    /** A person locks it: nothing in it is asked for any more, though the core has not said yet that it is locked. */
    private val leaving = mutableSetOf<Long>()
    private var looking: Job? = null

    private val insides = ConcurrentHashMap<Long, Long>()
    private val ends = ConcurrentHashMap<Long, List<Long>>()

    /** Work that may open a vault by itself and that the core does not list as a run. */
    private var working = 0

    fun isOpen(vault: Long): Boolean = synchronized(turn) { vault in opened }

    /** A person looks at something in it or changes it. Whether they may. */
    fun use(vault: Long): Boolean =
        synchronized(turn) {
            opened[vault]?.also { it.usedAt = now() } != null
        }

    /** How the screens see a vault. */
    fun seen(status: VaultStatus): VaultStatus =
        if (status.unlocked && !isOpen(status.vault.id)) status.copy(unlocked = false) else status

    /** A person opens a vault, whichever way. [work] gives it back once its password was right. */
    suspend fun opening(work: suspend () -> VaultStatus): VaultStatus {
        synchronized(turn) { opening += 1 }
        var status: VaultStatus? = null
        try {
            status = work()
            val after =
                status.vault.lockAfterSecs?.toLong()
                    ?: runCatching { live.settingInt(LOCK_AFTER) }.getOrDefault(LOCK_AFTER_DEFAULT_S)
            synchronized(turn) {
                val id = status.vault.id
                opened[id] = Opening(after * MILLIS, now())
                byThemselves -= id
                leaving -= id
                if (!heardMeanwhile.remove(id)) expected += id
            }
        } finally {
            synchronized(turn) {
                opening -= 1
                if (opening == 0) {
                    byThemselves += heardMeanwhile.filter { it !in opened }
                    heardMeanwhile.clear()
                }
            }
            look()
        }
        // After it counts as open: whoever hears this asks for what is in it.
        tell(Event.VaultUnlocked(status.vault.id))
        return status
    }

    /** What the core says, before anybody else hears it. Whether the screens are to be told. */
    fun hear(event: Event): Boolean =
        when (event) {
            is Event.VaultUnlocked -> {
                synchronized(turn) {
                    val id = event.vaultId
                    when {
                        opening > 0 -> {
                            heardMeanwhile += id
                        }

                        expected.remove(id) || id in opened -> {}

                        else -> {
                            byThemselves += id
                        }
                    }
                }
                look()
                false
            }

            is Event.VaultLocked -> {
                synchronized(turn) {
                    val id = event.vaultId
                    byThemselves -= id
                    // Said before the word of a person's opening, so older than that.
                    if (id in expected) false else leaving.remove(id) or (opened.remove(id) != null)
                }
            }

            is Event.DefinitionsChanged -> {
                // A number that is free again can come to mean another place.
                insides.clear()
                true
            }

            is Event.Missed -> {
                scope.launch { quietly { compare() } }
                true
            }

            is Event.SyncRunFinished -> {
                look()
                true
            }

            else -> {
                true
            }
        }

    fun leave(vault: Long) {
        synchronized(turn) { if (opened.remove(vault) != null) leaving += vault }
    }

    fun leaveAll() {
        synchronized(turn) {
            leaving += opened.keys
            opened.clear()
        }
    }

    /** Some of what the core said was lost: it is asked instead. */
    private suspend fun compare() {
        val open =
            live
                .vaults()
                .filter { it.unlocked }
                .map { it.vault.id }
                .toSet()
        val gone =
            synchronized(turn) {
                expected.clear()
                byThemselves += open - opened.keys
                (opened.keys - open).also { opened -= it }
            }
        gone.forEach { tell(Event.VaultLocked(it, LockReason.USER)) }
        look()
    }

    /**
     * Ferry comes to the front. When this returns, nothing that is drawn can show what is in a vault nobody opened, nor
     * in one nobody has used for the time after which it locks: syncs use it too, and would keep it open for ever.
     */
    fun returned() {
        expire()
        quietly { lockUnused() }
        look()
    }

    private fun expire() {
        val ended =
            synchronized(turn) {
                opened
                    .filter { (id, one) ->
                        one.lockAfterMs > 0 && now() - one.usedAt >= one.lockAfterMs && !isCarriedFor(id)
                    }.keys
                    .toList()
                    .onEach {
                        opened -= it
                        byThemselves += it
                    }
            }
        ended.forEach { tell(Event.VaultLocked(it, LockReason.IDLE)) }
    }

    /** Locks those that nobody opened and nothing uses. */
    fun lockUnused() = lock(unused())

    private fun unused(): Set<Long> {
        val candidates = synchronized(turn) { byThemselves.toSet() }
        return candidates.filterNot(::isUsed).toSet()
    }

    private fun lock(vaults: Set<Long>) {
        for (id in vaults) {
            synchronized(turn) {
                if (opening == 0 && id in byThemselves && !isUsed(id)) {
                    byThemselves -= id
                    quietly { live.lockVault(id) }
                }
            }
        }
    }

    /** To lock it now would end a run, a copy or a change half way. */
    private fun isUsed(vault: Long): Boolean {
        if (synchronized(turn) { working > 0 }) return true
        if (isCarriedFor(vault)) return true
        return live.runningSyncs().any { run ->
            ends[run.syncId()]?.any { vaultOf(it) == vault } ?: true
        }
    }

    private fun isCarriedFor(vault: Long): Boolean =
        transfers().any { job ->
            listOfNotNull(job.sourceLocationId, job.destLocationId).any { vaultOf(it) == vault }
        }

    /** Looks until everything nobody opened is locked. It must be free twice: one sync may follow on another. */
    private fun look() {
        synchronized(turn) {
            if (looking?.isActive == true || (byThemselves.isEmpty() && opened.isEmpty())) return
            looking =
                scope.launch {
                    quietly {
                        var free = emptySet<Long>()
                        do {
                            delay(LOOK_MS)
                            expire()
                            val also = unused()
                            lock(also intersect free)
                            free = also
                        } while (synchronized(turn) { goesOn() })
                    }
                }
        }
    }

    private fun goesOn(): Boolean {
        val more = byThemselves.isNotEmpty()
        if (!more) looking = null
        return more
    }

    /** [work] may open a vault with the kept password, though no run of it is listed. */
    suspend fun <T> working(work: suspend () -> T): T {
        synchronized(turn) { working += 1 }
        try {
            return work()
        } finally {
            synchronized(turn) { working -= 1 }
            look()
        }
    }

    fun learn(location: LocationRecord) {
        insides[location.id] = location.vaultId?.takeIf { location.kind == LocationKind.VAULT } ?: NONE
    }

    fun learn(sync: SyncOverview) {
        ends[sync.sync.id] = sync.ends
    }

    /** The vault a location is inside of, also when it is a folder in it. It never changes. */
    fun vaultOf(location: Long): Long? {
        if (!insides.containsKey(location)) quietly { runBlocking { learn(live.location(location)) } }
        return insides[location]?.takeIf { it != NONE }
    }

    suspend fun vaultAt(location: Long): Long? {
        if (!insides.containsKey(location)) quietly { learn(live.location(location)) }
        return insides[location]?.takeIf { it != NONE }
    }

    private companion object {
        const val LOCK_AFTER = "security.vault_lock_after_secs"
        const val LOCK_AFTER_DEFAULT_S = 600L
        const val MILLIS = 1000L
        const val LOOK_MS = 1000L
        const val NONE = -1L
    }
}
