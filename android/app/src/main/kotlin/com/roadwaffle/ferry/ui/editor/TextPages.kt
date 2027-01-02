package com.roadwaffle.ferry.ui.editor

/**
 * A text too large to edit, a page at a time. Pages are cut at fixed places in the file, so that any of them can
 * be read alone; what stands across a cut belongs whole to the page it begins in.
 */
internal object TextPages {
    const val SIZE = 256 * 1024

    /** What is read before and after a page, to see what stands across its edges. */
    private const val EDGE = 4

    fun count(size: Long): Int = ((size + SIZE - 1) / SIZE).toInt().coerceAtLeast(1)

    /** Which bytes of the file to read for a page. */
    fun range(
        page: Int,
        size: Long,
    ): LongRange {
        val start = page.toLong() * SIZE
        return maxOf(0, start - EDGE) until minOf(size, start + SIZE + EDGE)
    }

    /** The encoding of the whole file, from its first page. */
    fun encodingOf(first: ByteArray): Encoding? {
        Encoding.marked(first)?.let { return it }
        // Not its last bytes: a character may be cut there, which would make good UTF-8 look like none.
        val whole = (first.size - EDGE).coerceAtLeast(0)
        return TextCodec.decode(first.copyOf(edge(first, whole, Encoding.UTF_8)))?.format?.encoding
    }

    /** The text of a page from the [bytes] of its [range]. */
    fun text(
        page: Int,
        size: Long,
        bytes: ByteArray,
        encoding: Encoding,
    ): String {
        val range = range(page, size)
        val start = (page.toLong() * SIZE - range.first).toInt()
        val mark = if (page == 0 && Encoding.marked(bytes) == encoding) encoding.markBytes.size else 0
        val from = maxOf(mark, edge(bytes, start.coerceAtMost(bytes.size), encoding))
        val to = maxOf(from, edge(bytes, (start + SIZE).coerceAtMost(bytes.size), encoding))
        val text =
            TextCodec.read(bytes, from, to, encoding.charset)
                // A page of something else within the text: shown byte for byte, as a whole file would be.
                ?: String(bytes, from, to - from, Charsets.ISO_8859_1)
        return text.withLineFeeds()
    }

    /** The first place from [at] on where nothing is cut in two: no character, and no line ending. */
    private fun edge(
        bytes: ByteArray,
        at: Int,
        encoding: Encoding,
    ): Int {
        if (at <= 0 || at >= bytes.size) return at.coerceIn(0, bytes.size)
        val wide = encoding == Encoding.UTF_16LE || encoding == Encoding.UTF_16BE
        if (wide) {
            fun unit(from: Int): Int {
                if (from < 0 || from + 1 >= bytes.size) return -1
                val one = bytes[from].toInt() and 0xFF
                val other = bytes[from + 1].toInt() and 0xFF
                return if (encoding == Encoding.UTF_16LE) one or (other shl 8) else (one shl 8) or other
            }
            val isCut = unit(at) in 0xDC00..0xDFFF || (unit(at) == '\n'.code && unit(at - 2) == '\r'.code)
            return if (isCut) at + 2 else at
        }
        if (bytes[at] == '\n'.code.toByte() && bytes[at - 1] == '\r'.code.toByte()) return at + 1
        if (encoding != Encoding.UTF_8) return at
        var end = at
        while (end < bytes.size && end - at < EDGE - 1 && bytes[end].toInt() and 0xC0 == 0x80) end++
        return end
    }
}
