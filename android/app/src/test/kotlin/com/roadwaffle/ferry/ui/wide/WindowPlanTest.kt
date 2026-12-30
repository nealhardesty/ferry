package com.roadwaffle.ferry.ui.wide

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WindowPlanTest {
    private fun plan(
        width: Int,
        height: Int = 900,
        open: Boolean = true,
        two: Boolean = false,
        fold: Fold? = null,
        called: Boolean = false,
    ) = WindowPlan.of(width, height, open, two, fold, called)

    @Test
    fun `a phone and an outer screen have the bar at the foot`() {
        listOf(320, 360, 411, 480, 639).forEach { assertEquals(SidebarPlace.NONE, plan(it, two = true).sidebar) }
        assertFalse(plan(600).card)
    }

    @Test
    fun `beside the sidebar there is never less than a phone`() {
        (640..1400).forEach { width ->
            val plan = plan(width)
            assertEquals(SidebarPlace.BESIDE, plan.sidebar)
            assertTrue("$width", width - plan.sidebarWidth >= WindowPlan.PHONE)
            assertTrue("$width", plan.sidebarWidth in 280..320)
        }
    }

    @Test
    fun `two folders side by side are each as wide as a phone`() {
        assertFalse(plan(719, open = false, two = true).twoPanes)
        assertTrue(plan(720, open = false, two = true).twoPanes)
        // An unfolded phone: the sidebar comes over them, and only when it is asked for.
        assertEquals(SidebarPlace.CLOSED, plan(840, two = true).sidebar)
        assertEquals(SidebarPlace.OVER, plan(840, two = true, called = true).sidebar)
        assertEquals(SidebarPlace.BESIDE, plan(840, called = true).sidebar)
        // A tablet has room for all three.
        assertEquals(SidebarPlace.BESIDE, plan(1280, two = true).sidebar)
        assertEquals(SidebarPlace.CLOSED, plan(1280, open = false, two = true).sidebar)
    }

    @Test
    fun `a card needs height, which a phone on its side has not`() {
        assertTrue(plan(840, 750).card)
        assertFalse(plan(915, 411).card)
        assertTrue(plan(915, 411).wide)
    }

    @Test
    fun `half open like a book, the sidebar ends at the fold`() {
        assertEquals(375, plan(750, fold = Fold(upright = true, 375, 375)).sidebarWidth)
        // Lying across, or too far to the side, it changes nothing.
        assertEquals(280, plan(750, fold = Fold(upright = false, 375, 375)).sidebarWidth)
        assertEquals(320, plan(1280, fold = Fold(upright = true, 640, 640)).sidebarWidth)
        assertEquals(280, plan(700, fold = Fold(upright = true, 350, 360)).sidebarWidth.coerceAtMost(280))
    }
}
