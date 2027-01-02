package com.roadwaffle.ferry.words

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R

/** What a name may be, and the next one that is free: the same rules on every platform (SPEC §9.1, §9.7). */
object FileNames {
    /** Why a name cannot be given. */
    enum class Fault(
        @param:StringRes val words: Int,
    ) {
        EMPTY(R.string.name_empty),
        SLASH(R.string.name_slash),
        DOTS(R.string.name_dots),
        TAKEN(R.string.name_taken),
    }

    /** The name without its ending, and the ending with its dot. A name that begins with the dot has none. */
    fun split(name: String): Pair<String, String> {
        val dot = name.lastIndexOf('.')
        return if (dot <= 0) name to "" else name.take(dot) to name.drop(dot)
    }

    /** `notes.md`, then `notes 2.md`, `notes 3.md`. */
    fun numbered(
        name: String,
        attempt: Int,
    ): String {
        if (attempt <= 1) return name
        val (stem, ending) = split(name)
        return "$stem $attempt$ending"
    }

    /** The first of those that is not taken. */
    fun free(
        name: String,
        isTaken: (String) -> Boolean,
    ): String = generateSequence(1) { it + 1 }.map { numbered(name, it) }.first { !isTaken(it) }

    /**
     * What is wrong with a name, or `null`. [taken] are the names in the folder; changing only the case of [old] is
     * a rename and no clash.
     */
    fun fault(
        name: String,
        taken: Set<String>,
        old: String? = null,
    ): Fault? {
        val trimmed = name.trim()
        return when {
            trimmed.isEmpty() -> Fault.EMPTY
            '/' in trimmed || '\u0000' in trimmed -> Fault.SLASH
            trimmed == "." || trimmed == ".." -> Fault.DOTS
            old != null && old.equals(trimmed, ignoreCase = true) -> null
            trimmed in taken -> Fault.TAKEN
            else -> null
        }
    }
}
