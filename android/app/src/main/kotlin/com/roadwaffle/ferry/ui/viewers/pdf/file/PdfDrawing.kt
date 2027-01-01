package com.roadwaffle.ferry.ui.viewers.pdf.file

import androidx.compose.ui.geometry.Rect
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.io.SequenceInputStream
import kotlin.math.max
import kotlin.math.min

/** Where something stands, in the page's own points: from the bottom left, whatever the page's box and turn. */
internal class Place(
    val left: Double,
    val low: Double,
    val right: Double,
    val high: Double,
) {
    val isEmpty get() = !(right > left && high > low)

    fun and(other: Place) =
        Place(max(left, other.left), max(low, other.low), min(right, other.right), min(high, other.high))

    companion object {
        fun of(value: Any?): Place? {
            val (one, two, three, four) =
                (value as? List<*>)?.takeIf { it.size >= 4 }?.map {
                    it as? Number
                        ?: return null
                }
                    ?: return null
            val (x, y) = (one.toDouble() to three.toDouble()) to (two.toDouble() to four.toDouble())
            return Place(min(x.first, x.second), min(y.first, y.second), max(x.first, x.second), max(y.first, y.second))
        }
    }
}

/** A change of the measure (ISO 32000-1, 8.3.3). */
internal class Measure(
    private val a: Double,
    private val b: Double,
    private val c: Double,
    private val d: Double,
    private val e: Double,
    private val f: Double,
) {
    /** This one first, then [after]. */
    fun then(after: Measure) =
        Measure(
            a * after.a + b * after.c,
            a * after.b + b * after.d,
            c * after.a + d * after.c,
            c * after.b + d * after.d,
            e * after.a + f * after.c + after.e,
            e * after.b + f * after.d + after.f,
        )

    fun x(
        x: Double,
        y: Double,
    ) = a * x + c * y + e

    fun y(
        x: Double,
        y: Double,
    ) = b * x + d * y + f

    /** The upright box round a box. */
    fun of(box: Place): Place {
        val x = listOf(x(box.left, box.low), x(box.right, box.low), x(box.left, box.high), x(box.right, box.high))
        val y = listOf(y(box.left, box.low), y(box.right, box.low), y(box.left, box.high), y(box.right, box.high))
        return Place(x.min(), y.min(), x.max(), y.max())
    }

    companion object {
        val SAME = Measure(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)

        fun of(value: Any?): Measure? {
            val n =
                (value as? List<*>)?.takeIf { it.size >= 6 }?.map { (it as? Number ?: return null).toDouble() }
                    ?: return null
            return Measure(n[0], n[1], n[2], n[3], n[4], n[5])
        }
    }
}

/** Reads the instructions that draw a page, and draws nothing: where pictures stand, and what is used of its things. */
internal class PdfDrawing(
    private val objects: PdfObjects,
    pages: PdfPageList,
    page: Int,
) {
    private val facts = pages.facts(page)
    private val turns = ((objects.get(facts["Rotate"]).asInt() ?: 0) / 90 % 4 + 4) % 4
    private val box = box()
    private val found = ArrayList<Place>()
    private var steps = 0
    private var drawn = 0
    private var left = MOST_BYTES

    /** What the page uses of its XObjects and fonts, by their names. */
    private val used = HashSet<String>()

    /** Whether a form or a font draws with the things of the page it is on. */
    private var borrows = false

    fun pictures(): List<Rect> {
        read()
        return found.map(::turned)
    }

    /** The names of the page's XObjects and fonts that it uses. Null where that cannot be told. */
    fun uses(): Set<String>? =
        try {
            read()
            used.takeUnless { borrows }
        } catch (_: PdfFault) {
            null
        }

    /** Where something stands as the renderer draws the page, as far as it is on it. */
    fun shown(at: Place): Rect? = at.and(box).takeUnless { it.isEmpty }?.let(::turned)

    /** How far down the page a point is. */
    fun down(
        x: Double,
        y: Double,
    ): Float = turned(Place(x, y, x, y)).top.coerceAtLeast(0f)

    /** As the renderer cuts the page: the crop box as far as it is on the medium. */
    private fun box(): Place {
        val medium = corners("MediaBox") ?: Place(0.0, 0.0, 612.0, 792.0)
        return corners("CropBox")?.and(medium) ?: medium
    }

    private fun corners(key: String) =
        Place.of((objects.get(facts[key]) as? List<*>)?.map(objects::get))?.takeUnless { it.isEmpty }

    private fun turned(at: Place): Rect {
        val box = box
        val (left, top, right, bottom) =
            when (turns) {
                0 -> listOf(at.left - box.left, box.high - at.high, at.right - box.left, box.high - at.low)
                1 -> listOf(at.low - box.low, at.left - box.left, at.high - box.low, at.right - box.left)
                2 -> listOf(box.right - at.right, at.low - box.low, box.right - at.left, at.high - box.low)
                else -> listOf(box.high - at.high, box.right - at.right, box.high - at.low, box.right - at.left)
            }
        return Rect(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
    }

    private fun read() {
        if (box.isEmpty) fault("no room on the page")
        val content = objects.get(facts["Contents"])
        val parts =
            (
                content as? List<*> ?: listOf(
                    content,
                )
            ).asSequence().map(objects::get).filterIsInstance<PdfStream>()
        // A word never goes on in the next part.
        val all = parts.flatMap { sequenceOf(opened(it), ByteArrayInputStream(SPACE)) }
        val from = SequenceInputStream(Iterators(all.iterator()))
        draw(from, things(facts["Resources"]), Measure.SAME, box, emptySet())
    }

    private class Iterators(
        private val from: Iterator<InputStream>,
    ) : java.util.Enumeration<InputStream> {
        override fun hasMoreElements() = from.hasNext()

        override fun nextElement() = from.next()
    }

    private fun opened(stream: PdfStream): InputStream = Counted(objects.open(stream))

    /** So that a small file cannot unpack to one without an end. */
    private inner class Counted(
        private val from: InputStream,
    ) : InputStream() {
        override fun read() = from.read().also { if (it >= 0) count(1) }

        override fun read(
            into: ByteArray,
            start: Int,
            count: Int,
        ) = from.read(into, start, count).also { count(it) }

        private fun count(more: Int) {
            if (more > 0) left -= more
            if (left < 0) fault("too much to read")
        }

        override fun close() = from.close()
    }

    private fun things(value: Any?) = objects.get(value) as? Map<*, *> ?: emptyMap<String, Any?>()

    private class State(
        val measure: Measure,
        val seen: Place,
    )

    /** The path that is being drawn: only how far it goes. */
    private class Path {
        private var left = Double.MAX_VALUE
        private var low = Double.MAX_VALUE
        private var right = -Double.MAX_VALUE
        private var high = -Double.MAX_VALUE
        var clips = false

        fun add(
            measure: Measure,
            x: Double,
            y: Double,
        ) {
            val (at, up) = measure.x(x, y) to measure.y(x, y)
            left = min(left, at)
            low = min(low, up)
            right = max(right, at)
            high = max(high, up)
        }

        fun place() = Place(left, low, right, high).takeIf { right >= left }
    }

    private fun draw(
        from: InputStream,
        things: Map<*, *>,
        begin: Measure,
        seen: Place,
        inside: Set<Int>,
    ) {
        val lexer = PdfLexer(PassingBytes(from), refs = false)
        val values = ArrayList<Any?>()
        val before = ArrayList<State>()
        var state = State(begin, seen)
        var path = Path()
        while (true) {
            val value = lexer.next()
            if (value is PdfEnd) return
            if (value !is PdfWord) {
                if (values.size >= MOST_BEFORE) values.clear()
                values += value
                continue
            }
            if (++steps > MOST_STEPS) fault("too much to read")
            when (value.text) {
                "q" -> {
                    if (before.size >= MOST_KEPT) fault("too much to keep")
                    before += state
                }

                "Q" -> {
                    if (before.isNotEmpty()) state = before.removeAt(before.lastIndex)
                }

                "cm" -> {
                    Measure.of(values.takeLast(6))?.let { state = State(it.then(state.measure), state.seen) }
                }

                "m", "l", "c", "v", "y" -> {
                    for ((x, y) in values.map { it as? Number ?: 0 }.chunked(2).filter { it.size == 2 }) {
                        path.add(state.measure, x.toDouble(), y.toDouble())
                    }
                }

                "re" -> {
                    val n = values.takeLast(4).mapNotNull { (it as? Number)?.toDouble() }
                    if (n.size == 4) {
                        for (x in listOf(
                            n[0],
                            n[0] + n[2],
                        )) {
                            for (y in listOf(n[1], n[1] + n[3])) path.add(state.measure, x, y)
                        }
                    }
                }

                "W", "W*" -> {
                    path.clips = true
                }

                "n", "S", "s", "f", "F", "f*", "B", "B*", "b", "b*" -> {
                    if (path.clips) path.place()?.let { state = State(state.measure, state.seen.and(it)) }
                    path = Path()
                }

                "Tf" -> {
                    val name = values.firstOrNull().asName()
                    if (name != null) font(name, things, inside)
                }

                "Do" -> {
                    val name = values.lastOrNull().asName()
                    if (name != null) thing(name, things, state, inside)
                }

                "BI" -> {
                    inline(lexer, state)
                }
            }
            values.clear()
        }
    }

    private fun font(
        name: String,
        things: Map<*, *>,
        inside: Set<Int>,
    ) {
        if (inside.isNotEmpty() || !used.add(name)) return
        val font = things(things(things["Font"])[name])
        // Its letters are small pages of their own, and may have nothing of their own to draw with.
        if (objects.get(font["Subtype"]).asName() == "Type3" && font["Resources"] == null) borrows = true
    }

    private fun thing(
        name: String,
        things: Map<*, *>,
        state: State,
        inside: Set<Int>,
    ) {
        if (inside.isEmpty()) used += name
        if (++drawn > MOST_DRAWN) fault("too much to draw")
        val stream = objects.get(things(things["XObject"])[name]) as? PdfStream ?: return
        when (objects.get(stream.facts["Subtype"]).asName()) {
            "Image" -> {
                if (objects.get(stream.facts["ImageMask"]) != true) add(state)
            }

            "Form" -> {
                if (stream.number in inside || inside.size >= DEEPEST) return
                val own = objects.get(stream.facts["Resources"]) as? Map<*, *>
                if (own == null) borrows = true
                val measure =
                    Measure.of(numbers(stream.facts["Matrix"]))?.then(state.measure) ?: state.measure
                val seen = Place.of(numbers(stream.facts["BBox"]))?.let { state.seen.and(measure.of(it)) } ?: state.seen
                draw(opened(stream), own ?: things, measure, seen, inside + stream.number)
            }
        }
    }

    private fun numbers(value: Any?) = (objects.get(value) as? List<*>)?.map(objects::get)

    private fun add(state: State) {
        val place = state.measure.of(Place(0.0, 0.0, 1.0, 1.0)).and(state.seen)
        if (!place.isEmpty) found += place
    }

    /** A picture among the instructions (8.9.7). Its bytes may look like anything, also like its end. */
    private fun inline(
        lexer: PdfLexer,
        state: State,
    ) {
        val facts = HashMap<String, Any?>()
        while (true) {
            val key = lexer.next()
            if (key is PdfEnd) return
            if (key == PdfWord("ID")) break
            if (key is PdfName) facts[key.text] = lexer.next()
        }

        fun fact(vararg names: String) = names.firstNotNullOfOrNull { facts[it] }
        if (fact("IM", "ImageMask") != true) add(state)
        lexer.at++
        if (fact("F", "Filter") == null) {
            val wide = fact("W", "Width").asLong() ?: 0
            val high = fact("H", "Height").asLong() ?: 0
            val bits = if (fact("IM", "ImageMask") == true) 1 else fact("BPC", "BitsPerComponent").asLong() ?: 8
            val colors =
                when (fact("CS", "ColorSpace").asName()) {
                    "RGB", "DeviceRGB" -> 3

                    "CMYK", "DeviceCMYK" -> 4

                    "G", "DeviceGray", null -> 1

                    // One of the page's own: not worth looking up.
                    else -> 0
                }
            if (wide in 0..MOST_WIDE && high in 0..MOST_WIDE && bits in 1..16 && colors > 0) {
                val there = lexer.at + (wide * bits * colors + 7) / 8 * high
                if (lexer.endsPicture(there, near = 3)) return
            }
        }
        if (!lexer.endsPicture(lexer.at, near = Int.MAX_VALUE)) fault("a picture without an end")
    }

    private companion object {
        val SPACE = byteArrayOf(10)
        const val MOST_BYTES = 96L * 1024 * 1024
        const val MOST_STEPS = 4_000_000
        const val MOST_DRAWN = 20_000
        const val MOST_BEFORE = 64
        const val MOST_KEPT = 10_000
        const val MOST_WIDE = 100_000L
        const val DEEPEST = 12
    }
}
