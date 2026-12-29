package com.roadwaffle.ferry.ui.wide

import kotlin.math.roundToInt

/** How two panes stand: chosen by the person, or left to the window. */
enum class Split { AUTO, SIDE, STACKED }

/** What two panes make of the room they have. */
enum class Arrangement {
    /** One pane has it all: there is only one, or the other waits behind it. */
    ONE,
    SIDE,
    STACKED,
}

/**
 * How two panes share the room beside the sidebar, or a whole phone (SPEC §16.1). Side by side each is at
 * least a small phone wide, since every screen is made for that. One above the other, each keeps room for
 * its bar and a few rows. Where neither fits, or while the keyboard takes the room, the pane in use has it
 * all and the other waits.
 */
data class PanePlan(
    val arrangement: Arrangement,
    /** Of the first pane, in dp, along the direction they share. */
    val first: Int,
) {
    companion object {
        /** A bar and three rows. */
        const val LOWEST = 220

        /** The divider, which is wide enough to take hold of. */
        const val DIVIDER = 12

        val One = PanePlan(Arrangement.ONE, 0)

        /** Which way they stand: as chosen when it fits, or else the way that does. */
        fun arrangement(
            width: Int,
            height: Int,
            split: Split,
        ): Arrangement {
            val side = width >= WindowPlan.PHONE * 2
            val stacked = height >= LOWEST * 2 + DIVIDER && width >= WindowPlan.NARROWEST
            return when {
                split == Split.STACKED && stacked -> Arrangement.STACKED
                side -> Arrangement.SIDE
                stacked -> Arrangement.STACKED
                else -> Arrangement.ONE
            }
        }

        fun of(
            width: Int,
            height: Int,
            split: Split,
            /** The first pane's part of the room, between 0 and 1. */
            share: Float,
            /** Where a fold parts this room, measured from its own start or top. */
            fold: Fold? = null,
        ): PanePlan {
            val arrangement = arrangement(width, height, split)
            if (arrangement == Arrangement.ONE) return One
            val side = arrangement == Arrangement.SIDE
            val room = (if (side) width else height) - DIVIDER
            // At exactly twice a phone the divider takes its few dp from both.
            val least = minOf(if (side) WindowPlan.PHONE else LOWEST, room / 2)
            val most = room - least
            // Half open, the fold is where the panes part, as long as both have room.
            val bend = fold?.takeIf { it.upright == side }?.let { (it.from + it.to - DIVIDER) / 2 }
            val first = bend?.takeIf { it in least..most } ?: (room * share).roundToInt().coerceIn(least, most)
            return PanePlan(arrangement, first)
        }

        /** The share a first pane of this size has, for a divider that is dragged. */
        fun share(
            first: Float,
            whole: Float,
        ): Float = if (whole <= DIVIDER) HALF else (first / (whole - DIVIDER)).coerceIn(0f, 1f)

        const val HALF = 0.5f
    }
}
