package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.Closeable
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.RandomAccessFile

/** Bytes that are looked at by their place. */
internal interface PdfBytes {
    /** The byte there, or -1 past the end. */
    fun at(place: Long): Int
}

/** A file that may be larger than memory: only the parts that were just looked at are held. */
internal class FileBytes(
    file: File,
) : PdfBytes,
    Closeable {
    private val from = RandomAccessFile(file, "r")
    val size = from.length()
    private val blocks = arrayOfNulls<ByteArray>(HELD)
    private val which = LongArray(HELD) { -1 }
    private val filled = IntArray(HELD)

    @Volatile private var closed = false

    override fun at(place: Long): Int {
        if (place !in 0 until size) return -1
        val slot = hold(place / BLOCK)
        val inside = (place % BLOCK).toInt()
        return if (inside < filled[slot]) blocks[slot]!![inside].toInt() and 0xFF else -1
    }

    /** How many were read, and -1 at the end. */
    fun read(
        place: Long,
        into: ByteArray,
        start: Int,
        count: Int,
    ): Int {
        if (place !in 0 until size) return -1
        val slot = hold(place / BLOCK)
        val inside = (place % BLOCK).toInt()
        val most = minOf(count, filled[slot] - inside)
        if (most <= 0) return -1
        blocks[slot]!!.copyInto(into, start, inside, inside + most)
        return most
    }

    private fun hold(block: Long): Int {
        if (closed) throw IOException("closed")
        val slot = (block % HELD).toInt()
        if (which[slot] == block) return slot
        val into = blocks[slot] ?: ByteArray(BLOCK).also { blocks[slot] = it }
        which[slot] = -1
        from.seek(block * BLOCK)
        var count = 0
        while (count < BLOCK) {
            val more = from.read(into, count, BLOCK - count)
            if (more < 0) break
            count += more
        }
        filled[slot] = count
        which[slot] = block
        return slot
    }

    /** May be called while another thread reads: that one then fails. */
    override fun close() {
        closed = true
        try {
            from.close()
        } catch (_: IOException) {
            // A file that was deleted meanwhile answers so (Android 17, shared storage). Nothing was written.
        }
    }

    private companion object {
        const val BLOCK = 16 * 1024
        const val HELD = 64
    }
}

internal class HeldBytes(
    private val bytes: ByteArray,
) : PdfBytes {
    override fun at(place: Long) = if (place in bytes.indices) bytes[place.toInt()].toInt() and 0xFF else -1
}

/** Bytes that come one after the other, as out of a packed stream. Only a little of what went by can be seen again. */
internal class PassingBytes(
    private val from: InputStream,
) : PdfBytes {
    private var before = ByteArray(BLOCK)
    private var now = ByteArray(BLOCK)
    private var start = 0L
    private var count = 0

    override fun at(place: Long): Int {
        while (place >= start + count) if (!next()) return -1
        if (place >= start) return now[(place - start).toInt()].toInt() and 0xFF
        val back = place - (start - BLOCK)
        if (back < 0) fault("gone by")
        return before[back.toInt()].toInt() and 0xFF
    }

    private fun next(): Boolean {
        if (count == BLOCK) {
            val spare = before
            before = now
            now = spare
            start += BLOCK
            count = 0
        }
        val more = from.read(now, count, BLOCK - count)
        if (more <= 0) return false
        count += more
        return true
    }

    private companion object {
        const val BLOCK = 32 * 1024
    }
}

/** A part of the file as a stream. */
internal class PartInput(
    private val from: FileBytes,
    private var place: Long,
    length: Long,
) : InputStream() {
    private var left = length

    override fun read(): Int {
        if (left <= 0) return -1
        left--
        return from.at(place++)
    }

    override fun read(
        into: ByteArray,
        start: Int,
        count: Int,
    ): Int {
        if (count == 0) return 0
        if (left <= 0) return -1
        val got = from.read(place, into, start, minOf(count.toLong(), left).toInt())
        if (got > 0) {
            place += got
            left -= got
        }
        return got
    }
}
