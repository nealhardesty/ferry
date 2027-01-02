package com.roadwaffle.ferry.ui.editor

/** Where a text has what is looked for, in order and without overlaps. */
internal class Matches(
    val query: String,
    private val starts: IntArray,
) {
    val size: Int get() = starts.size
    val length: Int get() = query.length

    fun start(index: Int): Int = starts[index]

    /** The first match that begins at [at] or later. */
    fun after(at: Int): Int {
        val found = starts.binarySearch(at)
        return if (found >= 0) found else -found - 1
    }

    /** The next one from the cursor on, and from the top again after the last. */
    fun next(from: Int): Int? = if (size == 0) null else after(from).let { if (it == size) 0 else it }

    fun previous(from: Int): Int? = if (size == 0) null else after(from).let { if (it == 0) size - 1 else it - 1 }

    /** Which match is exactly this piece of the text. */
    fun indexOf(
        start: Int,
        end: Int,
    ): Int? = starts.binarySearch(start).takeIf { it >= 0 && end - start == length }

    companion object {
        /** More than anybody steps through, and few enough to stay quick. */
        const val MOST = 100_000
    }
}

internal object TextSearch {
    /** Capitals or not, as everywhere in Ferry. [goesOn] ends a search that nobody waits for any more. */
    fun find(
        text: String,
        query: String,
        goesOn: () -> Boolean = { true },
    ): Matches {
        var starts = IntArray(64)
        var size = 0
        var at = if (query.isEmpty()) -1 else text.indexOf(query, ignoreCase = true)
        while (at >= 0 && size < Matches.MOST && goesOn()) {
            if (size == starts.size) starts = starts.copyOf(size * 2)
            starts[size++] = at
            at = text.indexOf(query, at + query.length, ignoreCase = true)
        }
        return Matches(query, starts.copyOf(size))
    }

    /** The whole text with every match replaced, those beyond the ones that are counted too. */
    fun replaceAll(
        text: String,
        query: String,
        by: String,
    ): String = if (query.isEmpty()) text else text.replace(query, by, ignoreCase = true)
}
