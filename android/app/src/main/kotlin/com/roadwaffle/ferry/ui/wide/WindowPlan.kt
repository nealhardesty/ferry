package com.roadwaffle.ferry.ui.wide

/** A fold that parts the window in two: where it is, in dp from the window's start or top. */
data class Fold(
    /** The fold runs from top to bottom, as in a book half open; otherwise it lies across, as in a laptop. */
    val upright: Boolean,
    val from: Int,
    val to: Int,
)

enum class SidebarPlace {
    /** The window is too narrow for one: the bar at the bottom is there instead. */
    NONE,
    CLOSED,

    /** Beside what it leads to. */
    BESIDE,

    /** Over it, for as long as it is wanted: two folders already take the width. */
    OVER,
}

/**
 * What fits in a window (SPEC §16.1). Everything follows from one number: nothing is ever
 * narrower than [PHONE], the width of a small phone, for which every screen is made.
 */
data class WindowPlan(
    val sidebar: SidebarPlace,
    /** The sidebar's width where there is one, in dp. */
    val sidebarWidth: Int,
    /** Two panes side by side, over all of the width or what the sidebar leaves of it. */
    val twoPanes: Boolean,
    /** Whether a short task (Settings, New Sync) is a card over the rest and not a whole screen. */
    val card: Boolean,
    /** Whether the sidebar and two panes side by side all fit. */
    val roomForAll: Boolean = false,
) {
    /** Two panes have the width to themselves, and the sidebar only lies over them. */
    val cramped: Boolean get() = twoPanes && !roomForAll
    val sidebarShown: Boolean get() = sidebar == SidebarPlace.BESIDE || sidebar == SidebarPlace.OVER
    val wide: Boolean get() = sidebar != SidebarPlace.NONE

    companion object {
        const val PHONE = 360

        /** The longest name of a sync state and its button fit in this. */
        const val NARROWEST = 280
        const val WIDEST = 320

        /** From here a sidebar and a phone's width stand side by side. */
        const val WIDE = NARROWEST + PHONE

        /** From here two folders do. */
        const val TWO = PHONE * 2

        /** Lower than this a card would hold two rows, so it is a whole screen. */
        const val CARD_HEIGHT = 480

        fun of(
            width: Int,
            height: Int,
            open: Boolean,
            wantsTwo: Boolean,
            fold: Fold? = null,
            /** Asked for just now, where it can only lie over two panes. */
            called: Boolean = false,
        ): WindowPlan {
            if (width < WIDE) return WindowPlan(SidebarPlace.NONE, 0, twoPanes = false, card = false)
            val two = wantsTwo && width >= TWO
            val side = sidebarWidth(width, fold)
            val place =
                when {
                    two && width - side < TWO -> if (called) SidebarPlace.OVER else SidebarPlace.CLOSED
                    !open -> SidebarPlace.CLOSED
                    else -> SidebarPlace.BESIDE
                }
            return WindowPlan(place, side, two, height >= CARD_HEIGHT, roomForAll = width - side >= TWO)
        }

        /** A third of the window or so. Half open like a book, the sidebar ends at the fold when it can. */
        private fun sidebarWidth(
            width: Int,
            fold: Fold?,
        ): Int {
            if (fold != null && fold.upright && fold.from >= NARROWEST && width - fold.to >= PHONE &&
                fold.from <= WIDEST_AT_FOLD
            ) {
                return fold.from
            }
            return (width * 36 / 100).coerceIn(NARROWEST, WIDEST)
        }

        private const val WIDEST_AT_FOLD = 440
    }
}
