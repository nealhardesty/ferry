package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.CancellationException

/**
 * Does something whose failure nobody needs to hear of: what is on screen
 * stays as it was. Being cancelled is not a failure and is passed on.
 */
inline fun quietly(work: () -> Unit) {
    try {
        work()
    } catch (stopped: CancellationException) {
        throw stopped
    } catch (_: Exception) {
        // Said nowhere on purpose: see above.
    }
}
