package com.roadwaffle.ferry.ui.vaults

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import kotlin.math.abs
import kotlin.math.log2

/**
 * Roughly how hard a password is to guess, for somebody who chooses one for a new vault (SPEC §10.6): its length and
 * variety, less what people reach for first. It is worked out here and kept nowhere.
 */
internal enum class PasswordStrength(
    @param:StringRes val title: Int,
    @param:StringRes val advice: Int,
) {
    EMPTY(R.string.strength_empty, R.string.strength_empty_advice),
    TOO_SHORT(R.string.strength_short, R.string.strength_short_advice),
    WEAK(R.string.strength_weak, R.string.strength_weak_advice),
    FAIR(R.string.strength_fair, R.string.strength_fair_advice),
    GOOD(R.string.strength_good, R.string.strength_good_advice),
    STRONG(R.string.strength_strong, R.string.strength_strong_advice),
    ;

    /** How many of four it fills. */
    val filled: Int get() = (ordinal - TOO_SHORT.ordinal).coerceAtLeast(0)

    companion object {
        /** The fewest characters a vault's password may have. */
        const val SHORTEST = 8
        const val STEPS = 4

        fun of(password: String): PasswordStrength =
            when {
                password.isEmpty() -> EMPTY
                password.length < SHORTEST -> TOO_SHORT
                else -> level(bits(password))
            }

        private fun level(bits: Double) =
            when {
                bits < 40 -> WEAK
                bits < 56 -> FAIR
                bits < 72 -> GOOD
                else -> STRONG
            }

        private fun bits(password: String): Double {
            var pool = 0
            if (password.any { it.isLowerCase() }) pool += 26
            if (password.any { it.isUpperCase() }) pool += 26
            if (password.any { it.isDigit() }) pool += 10
            if (password.any { it == ' ' }) pool += 1
            if (password.any { it in '!'..'~' && !it.isLetterOrDigit() }) pool += 32
            if (password.any { it.code > ASCII }) pool += 64
            var bits = password.length * log2(pool.coerceAtLeast(2).toDouble())

            // What people reach for is what a guesser tries first.
            val lowered = password.lowercase()
            val different = lowered.toSet().size
            if (different <= 2) {
                bits *= 0.15
            } else if (different <= 4) {
                bits *= 0.5
            }
            if (common.any { it in lowered }) bits *= 0.45
            if (neighbours(lowered) * 2 >= password.length) bits *= 0.4
            // A word is worth far less than its letters, but several that have nothing to do with each other add up.
            val words = lowered.split(Regex("\\P{L}+")).count { it.length >= 3 }
            val letters = password.count { it.isLetter() }
            if (words >= 2 && letters * 10 >= password.length * 8) {
                bits = minOf(bits, words * 11.0 + (password.length - letters) * 4 + 16)
            }
            return bits
        }

        /** How many characters go on with a row such as `abcd`, `4321` or `qwerty`. */
        private fun neighbours(text: String): Int =
            text.zipWithNext().count { (one, two) -> abs(two - one) <= 1 } +
                rows.sumOf { row -> row.windowed(4).count { it in text } * 4 }

        private const val ASCII = 127
        private val rows = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
        private val common =
            listOf(
                "password",
                "passwort",
                "letmein",
                "welcome",
                "iloveyou",
                "dragon",
                "monkey",
                "football",
                "sunshine",
                "princess",
                "admin",
                "login",
                "secret",
                "cryptomator",
                "ferry",
                "vault",
            )
    }
}
