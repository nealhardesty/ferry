package com.roadwaffle.ferry.ui.wide

import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.words.parentPath

/** What is carried into a folder, from the other pane or by a finger. */
data class DropPlan(
    val what: Selection,
    /** Within a location things move, and onto another one they are copied, as on an iPad. */
    val moves: Boolean,
) {
    companion object {
        /** `null` where nothing would happen: onto the folder they are in, onto themselves, or into themselves. */
        fun of(
            carried: Selection,
            onto: Place.Folder,
        ): DropPlan? {
            val same = carried.locationId == onto.locationId
            val paths =
                carried.paths.distinct().filter { path ->
                    !same || (parentPath(path) != onto.path && onto.path != path && !onto.path.startsWith("$path/"))
                }
            return if (paths.isEmpty()) null else DropPlan(Selection(carried.locationId, paths), moves = same)
        }
    }
}
