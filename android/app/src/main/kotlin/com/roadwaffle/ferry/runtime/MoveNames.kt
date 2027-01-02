package com.roadwaffle.ferry.runtime

import java.text.Normalizer
import java.util.Locale

/** Names as the phone's shared storage sees them: it ignores upper and lower case, and refuses some characters. */
internal object MoveNames {
    private const val LONGEST = 255
    private val plain = Regex("[^\\\\:*?\"<>|\\p{Cntrl}]*[^\\\\:*?\"<>|\\p{Cntrl}. ]")

    /**
     * Two names are one there when they have a key in common. The first is the core's own rule (`fold_name`: composed,
     * then each letter small); the second is the storage's, for which "ß" is "ss" as well.
     */
    fun keys(name: String): Set<String> = setOf(small(composed(name)), small(large(composed(name))))

    /** Worth a question to the storage. Every other name is taken by any phone. */
    fun isDoubtful(name: String): Boolean = !plain.matches(name) || name.toByteArray().size > LONGEST

    private fun composed(text: String) = Normalizer.normalize(text, Normalizer.Form.NFC)

    // Letter by letter: a whole word would be folded by its last letter too ("ς").
    private fun small(text: String) = composed(each(text) { it.lowercase(Locale.ROOT) })

    /** "ı" has no other form there, and would come back as "i". */
    private fun large(text: String) = each(text) { if (it == "ı") it else it.uppercase(Locale.ROOT) }

    private fun each(
        text: String,
        change: (String) -> String,
    ) = buildString { text.codePoints().forEach { append(change(String(Character.toChars(it)))) } }
}
