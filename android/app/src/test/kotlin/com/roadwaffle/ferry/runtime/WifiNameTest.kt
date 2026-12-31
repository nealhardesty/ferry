package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WifiNameTest {
    @Test
    fun `only a name in quotes is one`() {
        assertEquals("Harbor", WifiName.of("\"Harbor\""))
        assertEquals("a \"b\"", WifiName.of("\"a \"b\"\""))
        assertNull(WifiName.of("<unknown ssid>"))
        assertNull(WifiName.of("0afe11"))
        assertNull(WifiName.of("\"\""))
        assertNull(WifiName.of(null))
    }
}
