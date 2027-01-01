package com.roadwaffle.ferry.ui.viewers.pdf.file

/** Reads the lists of places: as tables, as streams, and as both (ISO 32000-1, 7.5.4 to 7.5.8). */
internal class PdfTables(
    private val bytes: FileBytes,
    private val objects: PdfObjects,
    private val head: Long,
) {
    class Read(
        val table: PdfTable,
        val trailer: Map<*, *>,
    )

    private val table = PdfTable()
    private var entries = 0

    /** Null where there is none that can be read. */
    fun read(): Read? {
        var trailer: Map<*, *>? = null
        val seen = HashSet<Long>()
        // The newest first: what it says of an object counts.
        var next: Long? = begin() ?: return null
        while (next != null) {
            val place = next
            if (!seen.add(place)) break
            val facts =
                try {
                    if (seen.size > MOST_TABLES) fault("too many")
                    section(place, seen)
                } catch (_: PdfFault) {
                    table.isWhole = false
                    break
                }
            if (trailer == null) trailer = facts
            next = facts["Prev"].asLong()
        }
        return trailer?.takeIf { it["Root"] is PdfRef }?.let { Read(table, it) }
    }

    private fun begin(): Long? {
        var at = bytes.size - MARK.length
        val least = maxOf(0, bytes.size - TAIL)
        while (at >= least && !isMark(at)) at--
        if (at < least) return null
        return try {
            PdfLexer(bytes, at + MARK.length, refs = false).next().asLong()
        } catch (_: PdfFault) {
            null
        }
    }

    private fun isMark(at: Long) = MARK.indices.all { bytes.at(at + it) == MARK[it].code }

    private fun section(
        place: Long,
        seen: MutableSet<Long>,
    ): Map<*, *> {
        if (head > 0) {
            try {
                return sectionAt(place + head, seen)
            } catch (_: PdfFault) {
                // Counted from the beginning of the file, then.
            }
        }
        return sectionAt(place, seen)
    }

    private fun sectionAt(
        place: Long,
        seen: MutableSet<Long>,
    ): Map<*, *> {
        val lexer = PdfLexer(bytes, place, refs = false)
        if (place < 0 || place >= bytes.size) fault("not in the file")
        if (lexer.next() != PdfWord("xref")) return stream(place)
        val start = lexer.at
        rows(start, free = false)
        val end = rows(start, free = null)
        val facts = PdfLexer(bytes, end).next() as? Map<*, *> ?: fault("no trailer")
        // What the table calls free may stand in the stream beside it, for readers that know of it.
        facts["XRefStm"].asLong()?.let {
            if (seen.add(it)) {
                runCatchingFault { stream(it + head) }
                    ?: runCatchingFault { stream(it) }
            }
        }
        rows(start, free = true)
        return facts
    }

    private fun <T> runCatchingFault(work: () -> T): T? =
        try {
            work()
        } catch (_: PdfFault) {
            null
        }

    /** Takes in the rows in use, or the free ones, or only passes them. Returns where the trailer's facts begin. */
    private fun rows(
        start: Long,
        free: Boolean?,
    ): Long {
        val lexer = PdfLexer(bytes, start, refs = false)
        while (true) {
            val first = lexer.next()
            if (first == PdfWord("trailer")) return lexer.at
            val from = first.asLong() ?: fault("no table")
            val count = lexer.next().asLong() ?: fault("no table")
            if (from < 0 || count < 0) fault("no table")
            for (row in 0 until count) {
                if (++entries > MOST_ENTRIES) fault("too many")
                val before = lexer.at
                val place = lexer.next()
                if (place == PdfWord("trailer")) {
                    // Fewer than it says.
                    lexer.at = before
                    break
                }
                lexer.next()
                val kind = (lexer.next() as? PdfWord)?.text
                if (place !is Long || kind !in KINDS) fault("no row")
                val number = (from + row).takeIf { it <= PdfTable.MOST }?.toInt() ?: continue
                if (free == null || (kind == "f") != free) continue
                if (table.knows(number)) continue
                if (free || place == 0L) table.free(number) else table.put(number, place)
            }
        }
    }

    private fun stream(place: Long): Map<*, *> {
        val stream = objects.readAt(place, null, locked = false).first as? PdfStream ?: fault("no table")
        val facts = stream.facts
        if (facts["Type"].asName() != "XRef") fault("no table")
        val widths = (facts["W"] as? List<*>)?.map { it.asInt() ?: 0 } ?: fault("no table")
        if (widths.size < 3 || widths.any { it !in 0..8 }) fault("no table")
        val size = facts["Size"].asLong() ?: 0
        val parts = (facts["Index"] as? List<*>)?.map { it.asLong() ?: 0 } ?: listOf(0L, size)
        val row = ByteArray(widths.sum())
        if (row.isEmpty()) fault("no table")

        fun field(at: Int): Long {
            val from = widths.take(at).sum()
            return (from until from + widths[at]).fold(0L) { sum, one -> sum shl 8 or (row[one].toLong() and 0xFF) }
        }
        objects.open(stream).use { from ->
            for ((first, count) in parts.chunked(2).filter { it.size == 2 }) {
                for (one in 0 until count) {
                    if (++entries > MOST_ENTRIES) fault("too many")
                    if (from.fillUp(row) < row.size) {
                        table.isWhole = false
                        return facts
                    }
                    val number = (first + one).takeIf { it in 0..PdfTable.MOST }?.toInt() ?: continue
                    if (table.knows(number)) continue
                    when (if (widths[0] == 0) 1L else field(0)) {
                        0L -> table.free(number)
                        1L -> if (field(1) in 0..bytes.size) table.put(number, field(1))
                        2L -> if (field(1) in 0..PdfTable.MOST) table.pack(number, field(1).toInt())
                    }
                }
            }
        }
        return facts
    }

    private companion object {
        const val MARK = "startxref"
        val KINDS = setOf("n", "f")
        const val TAIL = 4096L
        const val MOST_TABLES = 4096
        const val MOST_ENTRIES = 50_000_000
    }
}
