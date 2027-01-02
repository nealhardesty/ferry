package com.roadwaffle.ferry.ui.vaults

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PasswordStrengthTest {
    private fun of(password: String) = PasswordStrength.of(password)

    @Test
    fun `length and variety count, and what people reach for does not`() {
        assertEquals(PasswordStrength.EMPTY, of(""))
        assertEquals(PasswordStrength.TOO_SHORT, of("Ab3-xyz"))
        assertEquals(PasswordStrength.WEAK, of("aaaaaaaaaaaaaaaa"))
        assertEquals(PasswordStrength.WEAK, of("Password1"))
        assertEquals(PasswordStrength.WEAK, of("12345678"))
        assertEquals(PasswordStrength.WEAK, of("qwertyuiop"))
        assertTrue(of("correct horse battery staple") >= PasswordStrength.GOOD)
        assertEquals(PasswordStrength.STRONG, of("v9-Kq2!xZr7&Lw4p"))
    }

    @Test
    fun `each step fills one more of four`() {
        assertEquals(listOf(0, 0, 1, 2, 3, 4), PasswordStrength.entries.map { it.filled })
    }
}
