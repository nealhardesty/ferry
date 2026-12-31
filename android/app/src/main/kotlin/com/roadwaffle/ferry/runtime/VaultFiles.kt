package com.roadwaffle.ferry.runtime

import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.LockReason

/** What is on the screen of a vault's files: it goes when the vault locks, and looking at it is use (SPEC §10.5). */
class VaultFiles(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val places: StateFlow<PlacesState>,
    private val scope: CoroutineScope,
    private val now: () -> Long = SystemClock::elapsedRealtime,
) {
    private val mutableClosed = MutableStateFlow<Map<Long, LockReason>>(emptyMap())

    /** The vaults, by the location that is their inside, whose lock closed a file that was open. */
    val closed: StateFlow<Map<Long, LockReason>> = mutableClosed.asStateFlow()

    private val told = mutableMapOf<Long, Long>()

    fun begin() {
        scope.launch {
            events.collect { event ->
                if (event is Event.VaultUnlocked) inside(event.vaultId)?.let { at -> mutableClosed.update { it - at } }
            }
        }
    }

    /** The location that is the inside of a vault. */
    fun inside(vault: Long): Long? =
        places.value.vaults
            .firstOrNull { it.vault.id == vault }
            ?.vault
            ?.locationId

    fun closedBy(
        location: Long,
        reason: LockReason,
    ) = mutableClosed.update { it + (location to reason) }

    /** Somebody does something with an open file. Asking for its details is what the vault counts. */
    fun used(
        location: Long,
        path: String,
    ) {
        val vault = places.value.vaults.firstOrNull { it.vault.locationId == location } ?: return
        val last = told[location]
        if (last != null && now() - last < betweenUses(vault.vault.lockAfterSecs)) return
        told[location] = now()
        scope.launch { quietly { core.stat(location, path) } }
    }
}

/** At most once a minute, or in a tenth of the time after which the vault locks where that is shorter. */
internal fun betweenUses(lockAfterSecs: UInt?): Long {
    val tenth = lockAfterSecs?.takeIf { it > 0u }?.let { it.toLong() * 1000 / 10 } ?: MINUTE_MS
    return minOf(tenth, MINUTE_MS)
}

private const val MINUTE_MS = 60_000L
