package com.roadwaffle.ferry.ui.editor.color

/** The inks of one line, small: a place and an ink in each number. */
internal class LineColors(
    /** What was open where the line begins, or `null` for a line that was changed since and is to be read again. */
    val begin: LineState?,
    val end: LineState,
    private val packed: IntArray,
) {
    val size get() = packed.size

    fun start(index: Int): Int = packed[index] shr INK_BITS

    fun ink(index: Int): Ink = INKS[packed[index] and INK_MASK]

    /** The same colors a little further on, until the line has been read again: nothing flickers while one types. */
    fun moved(
        from: Int,
        by: Int,
    ): LineColors {
        val moved = ArrayList<Int>(size)
        for (one in packed) {
            val start = one shr INK_BITS
            val to = if (start >= from) maxOf(start + by, from) else start
            if (moved.isNotEmpty() && (moved.last() shr INK_BITS) >= to) moved.removeAt(moved.lastIndex)
            moved += pack(to, one and INK_MASK)
        }
        return LineColors(null, end, moved.toIntArray())
    }

    /** The first part of a line that was cut at [column]. */
    fun cut(column: Int) = LineColors(null, end, packed.filter { it shr INK_BITS < column }.toIntArray())

    companion object {
        private const val INK_BITS = 4
        private const val INK_MASK = (1 shl INK_BITS) - 1
        private val INKS = Ink.entries.toTypedArray()

        private fun pack(
            start: Int,
            ink: Int,
        ) = (start shl INK_BITS) or ink

        fun of(
            begin: LineState,
            end: LineState,
            inks: Inks,
        ) = LineColors(begin, end, IntArray(inks.size) { pack(inks.start(it), inks.ink(it).ordinal) })

        fun plain(state: LineState) = LineColors(state, state, IntArray(0))
    }
}

/**
 * The colors of a whole text. They are made on a thread of their own, a handful of lines at a time, and every
 * change says at once which lines are no longer as they were.
 */
internal class ColorTable {
    private val lines = ArrayList<LineColors?>()

    val size: Int @Synchronized get() = lines.size

    @Synchronized
    fun reset(count: Int) {
        lines.clear()
        repeat(count) { lines += null }
    }

    @Synchronized
    fun line(index: Int): LineColors? = lines.getOrNull(index)

    @Synchronized
    fun put(
        index: Int,
        colors: LineColors,
    ) {
        if (index in lines.indices) lines[index] = colors
    }

    @Synchronized
    fun inserted(
        startLine: Int,
        startColumn: Int,
        endLine: Int,
        endColumn: Int,
    ) {
        val first = lines.getOrNull(startLine)
        if (startLine == endLine) {
            if (first != null) lines[startLine] = first.moved(startColumn, endColumn - startColumn)
            return
        }
        if (first != null) lines[startLine] = first.cut(startColumn)
        lines.addAll(minOf(startLine + 1, lines.size), List(endLine - startLine) { null })
    }

    @Synchronized
    fun deleted(
        startLine: Int,
        startColumn: Int,
        endLine: Int,
        endColumn: Int,
    ) {
        val first = lines.getOrNull(startLine)
        if (startLine == endLine) {
            if (first != null) lines[startLine] = first.moved(startColumn, startColumn - endColumn)
            return
        }
        if (first != null) lines[startLine] = first.cut(startColumn)
        lines.subList(minOf(startLine + 1, lines.size), minOf(endLine + 1, lines.size)).clear()
    }

    /**
     * The first line from [from] on whose colors are not right, when [state] is open where that line begins; and
     * what is open at its start. `null` when all of them are.
     */
    @Synchronized
    fun firstWrong(
        from: Int,
        state: LineState,
    ): Pair<Int, LineState>? {
        var open = state
        for (index in from until lines.size) {
            val line = lines[index]
            val begin = line?.begin
            if (line == null || begin == null || (begin !== open && begin != open)) return index to open
            open = line.end
        }
        return null
    }
}
