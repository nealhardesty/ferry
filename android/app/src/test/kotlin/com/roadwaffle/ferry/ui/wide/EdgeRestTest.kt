package com.roadwaffle.ferry.ui.wide

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EdgeRestTest {
    @Test
    fun whatComesInAcrossTheFootDoesNotScroll() {
        val rest = EdgeRest()
        assertFalse((1000 downTo 800 step 8).any { rest.goesOn(20f, it.toFloat()) })
    }

    @Test
    fun whatRestsAtTheFootScrollsAfterAMoment() {
        val rest = EdgeRest()
        val answers = List(20) { rest.goesOn(20f, 950f) }
        assertFalse(answers.take(5).any { it })
        assertTrue(answers.last())
    }

    @Test
    fun carriedTowardsTheTopItScrollsAndTurnedBackItStops() {
        val rest = EdgeRest()
        assertTrue((100 downTo 40 step 3).map { rest.goesOn(-20f, it.toFloat()) }.last())
        assertFalse(rest.goesOn(-20f, 60f))
    }

    @Test
    fun theTimeIsCountedFromTheEdgeOn() {
        val rest = EdgeRest()
        repeat(50) { assertEquals(false, rest.goesOn(0f, 500f)) }
        assertFalse(rest.goesOn(20f, 950f))
    }
}
