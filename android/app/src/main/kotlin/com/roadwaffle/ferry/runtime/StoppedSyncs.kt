package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncTrigger

/**
 * The syncs a person stopped that may start again by themselves: what a stopped run had copied is a change of the
 * folder, and a sync that runs when files change runs for it (SPEC §5.7). Stop alone does not hold there, so the
 * screens offer Turn Off beside it. Until the sync ran to its end, or somebody started it.
 */
internal class StoppedSyncs(
    private val core: CoreInterface,
) {
    private val mutableIds = MutableStateFlow(emptySet<Long>())
    val ids: StateFlow<Set<Long>> = mutableIds.asStateFlow()

    fun stopped(sync: Long) = mutableIds.update { it + sync }

    /** Whether Stop may not last for it. */
    fun mayStartAgain(
        sync: SyncOverview,
        stopped: Set<Long> = ids.value,
    ): Boolean {
        val now = sync.sync.settings
        return sync.sync.id in stopped && now.enabled && now.triggers.any { it is SyncTrigger.OnChange }
    }

    /** The one way that holds: nothing starts it until it is turned on again. What runs now ends. */
    suspend fun turnOff(sync: Long) {
        core.setSyncEnabled(sync, false)
        core.runningSyncs().filter { it.syncId() == sync }.forEach { it.cancel() }
        mutableIds.update { it - sync }
    }

    fun hear(event: Event) {
        when (event) {
            is Event.SyncRunStarted -> {
                if (event.trigger != RunTrigger.ON_CHANGE) mutableIds.update { it - event.syncId }
            }

            is Event.SyncRunFinished -> {
                val whole = event.result == RunResult.DONE || event.result == RunResult.DONE_WITH_ISSUES
                if (whole) mutableIds.update { it - event.syncId }
            }

            else -> {}
        }
    }
}
