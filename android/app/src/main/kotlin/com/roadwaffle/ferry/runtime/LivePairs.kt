package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunResult

/** One of the other folders of a sync while a run is under way: reading, planned, copying, finished. */
data class LivePair(
    val pairId: Long,
    /** How many changes there are; `null` while both folders are being read. */
    val total: ULong? = null,
    val done: ULong = 0u,
    /** How it ended here, which can be long before the run ends. */
    val result: RunResult? = null,
    val detail: String? = null,
)

/** What one event of the run says of its folders. The run's own progress is asked of the core. */
internal fun LiveRun.hear(event: Event): LiveRun =
    when (event) {
        is Event.SyncPairScanning -> with(event.pairId) { it }
        is Event.SyncPairPlanned -> with(event.pairId) { it.copy(total = event.summary.changes) }
        is Event.SyncItemFinished -> with(event.pairId) { it.copy(done = it.done + 1u) }
        is Event.SyncPairFinished -> with(event.pairId) { it.copy(result = event.result, detail = event.detail) }
        else -> this
    }

private fun LiveRun.with(
    pairId: Long,
    change: (LivePair) -> LivePair,
): LiveRun {
    val known = pairs.any { it.pairId == pairId }
    val all = if (known) pairs else pairs + LivePair(pairId)
    return copy(pairs = all.map { if (it.pairId == pairId) change(it) else it })
}
