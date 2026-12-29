package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceNameTest {
    @Test
    fun `a phone that unfolds stays a phone, however wide it is`() {
        // Shut, open, and open where one of the two signs is missing.
        assertFalse(isTablet(smallestWidthDp = 370, folds = true, makesCalls = true))
        assertFalse(isTablet(smallestWidthDp = 750, folds = true, makesCalls = true))
        assertFalse(isTablet(smallestWidthDp = 750, folds = true, makesCalls = false))
        assertFalse(isTablet(smallestWidthDp = 750, folds = false, makesCalls = true))
    }

    @Test
    fun `what is wide and neither folds nor makes calls is a tablet`() {
        assertTrue(isTablet(smallestWidthDp = 800, folds = false, makesCalls = false))
        assertTrue(isTablet(smallestWidthDp = 600, folds = false, makesCalls = false))
        assertFalse(isTablet(smallestWidthDp = 599, folds = false, makesCalls = false))
    }
}
