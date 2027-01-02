package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Test

/** Which names are one in the phone's shared storage, and which it may refuse. */
class MoveNamesTest {
    private fun areOne(
        one: String,
        two: String,
    ) = MoveNames.keys(one).intersect(MoveNames.keys(two)).isNotEmpty()

    @Test
    fun `names that differ in case or in how a letter is written are one`() {
        val pairs =
            mapOf(
                ("A.txt" to "a.txt") to true,
                ("ÄRGER" to "ärger") to true,
                ("caf\u00e9" to "cafe\u0301") to true,
                ("Straße" to "STRASSE") to true,
                ("ΟΔΟΣ" to "οδος") to true,
                ("a.txt" to "b.txt") to false,
                ("cafe" to "café") to false,
                ("ılık" to "ilik") to false,
            )
        for ((names, one) in pairs) assertEquals(names.toString(), one, areOne(names.first, names.second))
    }

    @Test
    fun `only names that a phone may refuse are asked about`() {
        val names =
            mapOf(
                "Letter 2.txt" to false,
                ".hidden" to false,
                "Öl & Gas (1).pdf" to false,
                "10:30.txt" to true,
                "why?" to true,
                "ends." to true,
                "ends " to true,
                "two\nlines" to true,
                "ä".repeat(128) to true,
            )
        for ((name, asked) in names) assertEquals(name, asked, MoveNames.isDoubtful(name))
    }
}
