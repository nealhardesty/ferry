package com.roadwaffle.ferry.ui.wide

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PanePlanTest {
    private fun plan(
        width: Int,
        height: Int,
        split: Split = Split.AUTO,
        share: Float = 0.5f,
        fold: Fold? = null,
    ) = PanePlan.of(width, height, split, share, fold)

    @Test
    fun `a phone stacks them, and a phone on its side or an unfolded one has them side by side`() {
        assertEquals(Arrangement.STACKED, plan(411, 850).arrangement)
        assertEquals(Arrangement.STACKED, plan(360, 640).arrangement)
        assertEquals(Arrangement.SIDE, plan(915, 411).arrangement)
        assertEquals(Arrangement.SIDE, plan(750, 832).arrangement)
        assertEquals(Arrangement.SIDE, plan(1280, 800).arrangement)
    }

    @Test
    fun `what was chosen holds where it fits, and gives way where it does not`() {
        assertEquals(Arrangement.STACKED, plan(1280, 800, Split.STACKED).arrangement)
        assertEquals(Arrangement.STACKED, plan(750, 832, Split.STACKED).arrangement)
        assertEquals(Arrangement.STACKED, plan(411, 850, Split.SIDE).arrangement)
        assertEquals(Arrangement.SIDE, plan(915, 411, Split.STACKED).arrangement)
    }

    @Test
    fun `where neither fits one pane has it all`() {
        assertEquals(Arrangement.ONE, plan(411, 400).arrangement)
        assertEquals(Arrangement.ONE, plan(200, 900).arrangement)
    }

    @Test
    fun `no pane is ever smaller than it can be used, however far the divider is dragged`() {
        for (width in 360..1400 step 7) {
            for (height in listOf(360, 452, 640, 850, 1280)) {
                for (split in Split.entries) {
                    for (share in listOf(0f, 0.2f, 0.5f, 1f)) {
                        val plan = plan(width, height, split, share)
                        val (room, least) =
                            when (plan.arrangement) {
                                Arrangement.ONE -> continue
                                Arrangement.SIDE -> width - PanePlan.DIVIDER to WindowPlan.PHONE - PanePlan.DIVIDER / 2
                                Arrangement.STACKED -> height - PanePlan.DIVIDER to PanePlan.LOWEST
                            }
                        assertTrue("$width $height $plan", plan.first >= least)
                        assertTrue("$width $height $plan", room - plan.first >= least)
                    }
                }
            }
        }
    }

    @Test
    fun `half open, the panes part at the fold that runs their way`() {
        val book = Fold(upright = true, 420, 420)
        assertEquals(420 - PanePlan.DIVIDER / 2, plan(840, 750, fold = book).first)
        assertEquals((840 - PanePlan.DIVIDER) / 2, plan(840, 750, fold = Fold(upright = false, 300, 300)).first)
        val laptop = Fold(upright = false, 400, 400)
        assertEquals(400 - PanePlan.DIVIDER / 2, plan(840, 800, Split.STACKED, fold = laptop).first)
        // Too far to one side to leave room for both.
        assertEquals((840 - PanePlan.DIVIDER) / 2, plan(840, 750, fold = Fold(upright = true, 200, 200)).first)
    }

    @Test
    fun `a dragged divider comes back where it was left`() {
        val share = PanePlan.share(500f, 1280f)
        assertEquals(500, plan(1280, 800, share = share).first)
    }
}
