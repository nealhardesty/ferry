package com.roadwaffle.ferry.ui.wide

import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** The strip takes room from a list, so it must not come and go with every short run (SPEC §16.1). */
class StripTimingTest {
    private fun seen(vararg steps: Pair<Said, Long>): List<Boolean> =
        runBlocking {
            flow {
                for ((said, lasts) in steps) {
                    emit(said)
                    delay(lasts)
                }
            }.steadied().toList()
        }

    @Test
    fun `a run that is over at once shows nothing`() {
        val end = LINGER_MS + 300
        assertEquals(listOf(false), seen(Said.NOTHING to 10, Said.RUNNING to 50, Said.NOTHING to end))
    }

    @Test
    fun `a run that lasts shows, and stays till its ending is known`() {
        val steps = arrayOf(Said.NOTHING to 10L, Said.RUNNING to SHORT_MS + 200, Said.NOTHING to 50L, Said.NEWS to 50L)
        assertEquals(listOf(false, true, false), seen(*steps, Said.NOTHING to LINGER_MS + 300))
    }

    @Test
    fun `news is shown at once, and runs one after the other are one strip`() {
        val steps = arrayOf(Said.NEWS to 50L, Said.NOTHING to 50L, Said.RUNNING to 50L, Said.NOTHING to 50L)
        assertEquals(listOf(true, false), seen(*steps, Said.RUNNING to 50L, Said.NOTHING to LINGER_MS + 300))
    }
}
