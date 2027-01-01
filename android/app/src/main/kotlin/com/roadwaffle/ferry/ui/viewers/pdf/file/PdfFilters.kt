package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.InputStream
import java.util.zip.DataFormatException
import java.util.zip.Inflater

/** Unpacks a stream while it is read (ISO 32000-1, 7.4). What is broken ends there: what came before it counts. */
internal object PdfFilters {
    fun open(
        from: InputStream,
        name: String,
        facts: Map<*, *>,
    ): InputStream =
        when (name) {
            "FlateDecode", "Fl" -> predicted(Inflated(from), facts)
            "LZWDecode", "LZW" -> predicted(Lzw(from, facts["EarlyChange"].asInt() ?: 1), facts)
            "ASCII85Decode", "A85" -> Ascii85(from)
            "ASCIIHexDecode", "AHx" -> AsciiHex(from)
            "RunLengthDecode", "RL" -> RunLength(from)
            else -> fault("packed in a way that only pictures are")
        }

    private fun predicted(
        from: InputStream,
        facts: Map<*, *>,
    ): InputStream {
        val kind = facts["Predictor"].asInt() ?: 1
        if (kind <= 1) return from
        val colors = facts["Colors"].asInt() ?: 1
        val bits = facts["BitsPerComponent"].asInt() ?: 8
        val columns = facts["Columns"].asInt() ?: 1
        if (colors !in 1..32 || bits !in setOf(1, 2, 4, 8, 16) ||
            columns !in 1..MOST_COLUMNS
        ) {
            fault("a row that cannot be")
        }
        return if (kind == 2) TiffRows(from, colors, bits, columns) else PngRows(from, colors, bits, columns)
    }

    private const val MOST_COLUMNS = 1 shl 20
}

/** A stream that is made piece by piece. */
internal abstract class PieceInput : InputStream() {
    protected var piece = ByteArray(0)
    protected var place = 0
    protected var end = 0
    private var done = false

    /** Fills [piece] anew, from [place] to [end]; false at the end of all. */
    protected abstract fun fill(): Boolean

    private fun ready(): Boolean {
        while (place >= end) {
            if (done) return false
            place = 0
            end = 0
            if (!fill()) done = true
        }
        return true
    }

    final override fun read(): Int = if (ready()) piece[place++].toInt() and 0xFF else -1

    final override fun read(
        into: ByteArray,
        start: Int,
        count: Int,
    ): Int {
        if (count == 0) return 0
        if (!ready()) return -1
        val most = minOf(count, end - place)
        piece.copyInto(into, start, place, place + most)
        place += most
        return most
    }
}

/** Reads as much as there is, up to all of [into]. */
internal fun InputStream.fillUp(
    into: ByteArray,
    start: Int = 0,
): Int {
    var count = start
    while (count < into.size) {
        val more = read(into, count, into.size - count)
        if (more <= 0) break
        count += more
    }
    return count - start
}

private class Inflated(
    private val from: InputStream,
) : PieceInput() {
    // The sum at the end is often wrong or missing, so the two bytes that ask for it are taken off here.
    private val inflater = Inflater(true)
    private val packed = ByteArray(8 * 1024)
    private var begun = false

    init {
        piece = ByteArray(32 * 1024)
    }

    override fun fill(): Boolean {
        try {
            while (true) {
                if (inflater.finished() || inflater.needsDictionary()) return finish()
                if (inflater.needsInput() && !feed()) return finish()
                end = inflater.inflate(piece)
                if (end > 0) return true
            }
        } catch (_: DataFormatException) {
            return finish()
        }
    }

    private fun feed(): Boolean {
        if (begun) {
            val count = from.read(packed)
            if (count > 0) inflater.setInput(packed, 0, count)
            return count > 0
        }
        begun = true
        var count = from.fillUp(packed)
        // Some files have an empty line before it.
        var skip = 0
        while (skip < minOf(count, 2) && packed[skip].toInt() in LINE) skip++
        if (!isHead(skip, count)) skip = 0
        if (isHead(skip, count)) skip += 2
        count -= skip
        if (count > 0) inflater.setInput(packed, skip, count)
        return count > 0
    }

    private fun isHead(
        at: Int,
        count: Int,
    ): Boolean {
        if (at + 1 >= count) return false
        val one = packed[at].toInt() and 0xFF
        return one and 0x0F == 8 && (one * 256 + (packed[at + 1].toInt() and 0xFF)) % 31 == 0
    }

    private fun finish(): Boolean {
        inflater.end()
        return false
    }

    override fun close() = inflater.end()

    private companion object {
        val LINE = setOf(0x0A, 0x0D)
    }
}

private class Lzw(
    private val from: InputStream,
    private val early: Int,
) : PieceInput() {
    private val before = IntArray(SIZE)
    private val last = ByteArray(SIZE)
    private val length = IntArray(SIZE)
    private var next = FIRST
    private var bits = 9
    private var old = -1
    private var held = 0
    private var count = 0
    private var over = false

    init {
        piece = ByteArray(SIZE + 1)
        for (code in 0 until 256) {
            last[code] = code.toByte()
            length[code] = 1
        }
    }

    private fun code(): Int {
        while (count < bits) {
            val byte = from.read()
            if (byte < 0) return END
            held = (held shl 8 or byte) and 0xFFFFFF
            count += 8
        }
        count -= bits
        return held shr count and ((1 shl bits) - 1)
    }

    override fun fill(): Boolean {
        if (over) return false
        var code = code()
        while (code == CLEAR) {
            next = FIRST
            bits = 9
            old = -1
            code = code()
        }
        val known = code < CLEAR || code in FIRST until next
        val isNew = old >= 0 && code == next && next < SIZE
        if (code == END || !(known || isNew)) {
            over = true
            return false
        }
        // One that is not there yet is the one before it with its own first byte again.
        val source = if (known) code else old
        end = length[source]
        var at = source
        for (place in end - 1 downTo 0) {
            piece[place] = last[at]
            at = before[at]
        }
        if (!known) piece[end++] = piece[0]
        if (old >= 0 && next < SIZE) {
            before[next] = old
            last[next] = piece[0]
            length[next] = length[old] + 1
            next++
            if (next + early >= (1 shl bits) && bits < 12) bits++
        }
        old = code
        return true
    }

    private companion object {
        const val SIZE = 4096
        const val CLEAR = 256
        const val END = 257
        const val FIRST = 258
    }
}

private class Ascii85(
    private val from: InputStream,
) : PieceInput() {
    private var over = false

    init {
        piece = ByteArray(4)
    }

    override fun fill(): Boolean {
        var value = 0L
        var count = 0
        while (count < 5 && !over) {
            val byte = from.read()
            when {
                byte == -1 || byte == '~'.code -> {
                    over = true
                }

                byte == 'z'.code && count == 0 -> {
                    piece.fill(0)
                    end = 4
                    return true
                }

                byte in '!'.code..'u'.code -> {
                    value = value * 85 + (byte - '!'.code)
                    count++
                }
            }
        }
        if (count < 2) return false
        repeat(5 - count) { value = value * 85 + 84 }
        for (place in 0 until 4) piece[place] = (value shr (24 - 8 * place)).toByte()
        end = count - 1
        return true
    }
}

private class AsciiHex(
    private val from: InputStream,
) : PieceInput() {
    private var over = false

    init {
        piece = ByteArray(1)
    }

    override fun fill(): Boolean {
        var half = -1
        while (!over) {
            val byte = from.read()
            if (byte == -1 || byte == '>'.code) {
                over = true
                break
            }
            val digit = PdfLexer.hex(byte)
            if (digit < 0) continue
            if (half >= 0) return put(half * 16 + digit)
            half = digit
        }
        return half >= 0 && put(half * 16)
    }

    private fun put(byte: Int): Boolean {
        piece[0] = byte.toByte()
        end = 1
        return true
    }
}

private class RunLength(
    private val from: InputStream,
) : PieceInput() {
    init {
        piece = ByteArray(128)
    }

    override fun fill(): Boolean {
        val length = from.read()
        if (length < 0 || length == 128) return false
        if (length < 128) {
            end = from.fillUp(if (piece.size == length + 1) piece else ByteArray(length + 1).also { piece = it })
            return end > 0
        }
        val byte = from.read()
        if (byte < 0) return false
        end = 257 - length
        if (piece.size < end) piece = ByteArray(128)
        piece.fill(byte.toByte(), 0, end)
        return true
    }
}

private class PngRows(
    private val from: InputStream,
    colors: Int,
    bits: Int,
    columns: Int,
) : PieceInput() {
    private val step = ((colors * bits + 7) / 8).coerceAtLeast(1)
    private var before = ByteArray(((colors.toLong() * bits * columns + 7) / 8).toInt())

    init {
        piece = ByteArray(before.size)
    }

    override fun fill(): Boolean {
        val how = from.read()
        if (how < 0) return false
        val spare = before
        before = piece
        piece = spare
        end = from.fillUp(piece)
        if (end == 0) return false
        for (at in 0 until end) {
            val left = if (at >= step) piece[at - step].toInt() and 0xFF else 0
            val up = before[at].toInt() and 0xFF
            val corner = if (at >= step) before[at - step].toInt() and 0xFF else 0
            val more =
                when (how) {
                    1 -> left
                    2 -> up
                    3 -> (left + up) / 2
                    4 -> nearest(left, up, corner)
                    else -> 0
                }
            piece[at] = (piece[at] + more).toByte()
        }
        piece.fill(0, end)
        return true
    }

    private fun nearest(
        left: Int,
        up: Int,
        corner: Int,
    ): Int {
        val guess = left + up - corner
        val (one, two, three) =
            Triple(
                kotlin.math.abs(guess - left),
                kotlin.math.abs(guess - up),
                kotlin.math.abs(guess - corner),
            )
        return if (one <= two && one <= three) {
            left
        } else if (two <= three) {
            up
        } else {
            corner
        }
    }
}

private class TiffRows(
    private val from: InputStream,
    private val colors: Int,
    private val bits: Int,
    private val columns: Int,
) : PieceInput() {
    init {
        piece = ByteArray(((colors.toLong() * bits * columns + 7) / 8).toInt())
    }

    override fun fill(): Boolean {
        end = from.fillUp(piece)
        if (end == 0) return false
        when (bits) {
            8 -> {
                for (at in colors until end) piece[at] = (piece[at] + piece[at - colors]).toByte()
            }

            16 -> {
                for (at in colors * 2 until end - 1 step 2) {
                    val sum = pair(at) + pair(at - colors * 2)
                    piece[at] = (sum shr 8).toByte()
                    piece[at + 1] = sum.toByte()
                }
            }

            else -> {
                val most = minOf(columns * colors, end * 8 / bits)
                for (one in colors until most) put(one, get(one) + get(one - colors))
            }
        }
        return true
    }

    private fun pair(at: Int) = (piece[at].toInt() and 0xFF shl 8) or (piece[at + 1].toInt() and 0xFF)

    private fun shift(one: Int) = 8 - bits - one * bits % 8

    private fun get(one: Int) = piece[one * bits / 8].toInt() shr shift(one) and ((1 shl bits) - 1)

    private fun put(
        one: Int,
        value: Int,
    ) {
        val mask = (1 shl bits) - 1
        val at = one * bits / 8
        piece[at] = (piece[at].toInt() and (mask shl shift(one)).inv() or (value and mask shl shift(one))).toByte()
    }
}
