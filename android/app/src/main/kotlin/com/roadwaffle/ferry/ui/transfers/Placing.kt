package com.roadwaffle.ferry.ui.transfers

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.words.parentPath

/** What is to be put into a folder that is being chosen. */
internal data class Placing(
    /** `null` for what came from another app. */
    val from: Selection?,
    val moves: Boolean = false,
) {
    /** Why it cannot go there, so that nothing is offered which would be refused or would do nothing. */
    @StringRes
    fun refused(
        location: Long,
        folder: String,
    ): Int? {
        if (from == null || from.locationId != location) return null
        return when {
            from.paths.any { folder == it || folder.startsWith("$it/") } -> R.string.destination_itself
            moves && from.paths.all { parentPath(it) == folder } -> R.string.destination_same
            else -> null
        }
    }
}
