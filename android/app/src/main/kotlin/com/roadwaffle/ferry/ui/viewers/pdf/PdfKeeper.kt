package com.roadwaffle.ferry.ui.viewers.pdf

import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.ReadingPlace
import java.util.concurrent.atomic.AtomicReference

/** Tells the core where a document is being read, one call after the other: the last thing said is what stays. */
internal class PdfKeeper(
    private val core: CoreInterface,
    private val launch: (suspend () -> Unit) -> Unit,
    private val locationId: Long,
    private val path: String,
) {
    private val waiting = AtomicReference<Pair<ReadingPlace, Boolean>?>(null)
    private val writing = Mutex()

    constructor(ferry: Ferry, locationId: Long, path: String) : this(ferry.core, ferry::launch, locationId, path)

    fun keep(
        place: ReadingPlace,
        /** The layout was just picked by the person, which makes it the choice for files opened from now on. */
        chosen: Boolean,
    ) {
        waiting.updateAndGet { before -> place to (chosen || before?.second == true) }
        launch(::settled)
    }

    /** Returns once everything said so far has been written down. */
    suspend fun settled() =
        writing.withLock {
            val (place, chosen) = waiting.getAndSet(null) ?: return@withLock
            quietly { core.setReadingPlace(locationId, path, place, chosen) }
        }
}
