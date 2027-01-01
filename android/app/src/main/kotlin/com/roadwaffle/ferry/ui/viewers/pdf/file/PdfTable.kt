package com.roadwaffle.ferry.ui.viewers.pdf.file

/** Where each object stands: at a place in the file, or packed in another object. Filled only where there are any. */
internal class PdfTable {
    private val parts = arrayOfNulls<LongArray>(MOST / PART + 1)

    /** Whether the whole of it could be read. What is not in it is then nowhere. */
    var isWhole = true

    /** The place in the file, or -1. */
    fun place(number: Int): Long = entry(number).let { if (it and KIND == PLACE) it shr 2 else -1 }

    /** The object it is packed in, or -1. */
    fun holder(number: Int): Int = entry(number).let { if (it and KIND == PACKED) (it shr 2).toInt() else -1 }

    fun knows(number: Int) = entry(number) != 0L

    fun put(
        number: Int,
        place: Long,
    ) = set(number, place shl 2 or PLACE)

    fun pack(
        number: Int,
        holder: Int,
    ) = set(number, holder.toLong() shl 2 or PACKED)

    fun free(number: Int) = set(number, FREE)

    private fun entry(number: Int) = if (number in 0..MOST) parts[number / PART]?.get(number % PART) ?: 0 else 0

    private fun set(
        number: Int,
        entry: Long,
    ) {
        if (number !in 0..MOST) return
        val part = parts[number / PART] ?: LongArray(PART).also { parts[number / PART] = it }
        part[number % PART] = entry
    }

    companion object {
        /** The largest number an object may have (annex C). */
        const val MOST = 8_388_607
        private const val PART = 256
        private const val KIND = 3L
        private const val PLACE = 1L
        private const val PACKED = 2L
        private const val FREE = 3L
    }
}
