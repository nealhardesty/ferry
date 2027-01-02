package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.ByteArrayOutputStream
import java.io.InputStream

/**
 * The objects of a document, each read when it is asked for (ISO 32000-1, 7.5). Where the list of their places is
 * wrong or missing, the whole file is looked through once for them.
 */
internal class PdfObjects(
    private val bytes: FileBytes,
    password: String?,
) {
    private val head = headPlace()
    private val scan by lazy { PdfScan(bytes, this) }
    private var table = PdfTable()

    /** Whether [table] is the one that was made by looking through the file. */
    private var isScanned = false
    var trailer: Map<*, *> = emptyMap<String, Any?>()
        private set

    /** What its strings and streams are locked with. */
    var lock: PdfLock? = null
        private set
    private var lockNumber = -1

    private val loading = HashSet<Int>()
    private val held = Kept<Any>(MOST_HELD)
    private val packs = Kept<Pack>(MOST_PACKED)

    /** How far streams without a true length may still be searched for their end. */
    private var searches = bytes.size * 4 + SEARCH
    private var noEndAfter = Long.MAX_VALUE

    init {
        val read = PdfTables(bytes, this, head).read()
        held.clear()
        if (read != null) {
            table = read.table
            trailer = read.trailer
            unlock(password)
        }
        if (!isDocument()) startAgain(password)
        if (!isDocument()) fault("no pages")
    }

    private fun isDocument() = (get((get(trailer["Root"]) as? Map<*, *>)?.get("Pages")) as? Map<*, *>) != null

    /** Goes by what stands in the file, whatever its list says. False where that was done already. */
    fun startAgain(password: String? = null): Boolean {
        if (isScanned) return false
        isScanned = true
        table = scan.table
        trailer = scan.trailer
        held.clear()
        packs.clear()
        if (lock == null) unlock(password)
        scan.unpack()
        held.clear()
        if (get(trailer["Root"]) !is Map<*, *>) scan.findRoot()?.let { trailer = mapOf("Root" to it) }
        return true
    }

    private fun unlock(password: String?) {
        val at = trailer["Encrypt"] ?: return
        lockNumber = (at as? PdfRef)?.number ?: -1
        val facts = get(at) as? Map<*, *> ?: fault("its lock is missing")
        val id = ((get(trailer["ID"]) as? List<*>)?.firstOrNull().let(::get) as? PdfText)?.bytes ?: ByteArray(0)
        lock = PdfLock.open(facts, id, password, ::get)
        held.clear()
        packs.clear()
    }

    private fun headPlace(): Long {
        for (place in 0L until minOf(bytes.size, HEAD)) {
            if (HEAD_MARK.indices.all { bytes.at(place + it) == HEAD_MARK[it].code }) return place
        }
        return 0
    }

    /** What a value is, wherever it stands. */
    fun get(value: Any?): Any? {
        var now = value
        repeat(MOST_STEPS) {
            now = load((now as? PdfRef ?: return now).number)
        }
        return null
    }

    private fun load(number: Int): Any? {
        held[number]?.let { return if (it === NOTHING) null else it }
        // Something that needs itself to be read, or a chain that is made to be long.
        if (loading.size >= MOST_LOADING || !loading.add(number)) return null
        try {
            val (value, size) = find(number)
            held.put(number, value ?: NOTHING, size)
            return value
        } finally {
            loading.remove(number)
        }
    }

    private fun find(number: Int): Pair<Any?, Long> {
        try {
            look(table, number)?.let { return it }
            if (table.isWhole || isScanned) return null to 1
        } catch (_: PdfFault) {
            if (isScanned) return null to 1
        }
        return try {
            scan.unpack()
            look(scan.table, number)
        } catch (_: PdfFault) {
            null
        } ?: (null to 1)
    }

    /** Null where the table has nothing. Otherwise the value, and how much was read for it. */
    private fun look(
        from: PdfTable,
        number: Int,
    ): Pair<Any?, Long>? {
        val place = from.place(number)
        if (place >= 0) {
            // Places are counted from the head of the document, which need not be that of the file.
            if (head > 0 && from === table && !isScanned) {
                try {
                    return read(place + head, number)
                } catch (_: PdfFault) {
                    // Some writers count from the file's.
                }
            }
            return read(place, number)
        }
        val holder = from.holder(number)
        if (holder < 0) return null
        // Two that hold each other would go round for ever.
        if (from.place(holder) < 0) fault("packed twice")
        return pack(holder).read(number)
    }

    private fun read(
        place: Long,
        number: Int,
    ): Pair<Any?, Long> {
        val (value, end) = readAt(place, number)
        return value to end - place
    }

    /** The object that begins at [place], and where it ends; for a stream, where its bytes begin. */
    fun readAt(
        place: Long,
        wanted: Int?,
        locked: Boolean = true,
    ): Pair<Any?, Long> {
        val begin = PdfLexer(bytes, place, refs = false)
        val number = begin.next().asInt() ?: fault("no object")
        val generation = begin.next().asInt() ?: fault("no object")
        if (begin.next() != PdfWord("obj") || number != (wanted ?: number)) fault("another object")
        val by = lock?.takeIf { locked && number != lockNumber }
        val lexer =
            PdfLexer(bytes, begin.at, unlock = by?.let { lock -> { text -> lock.string(text, number, generation) } })
        val value = lexer.next()
        if (value is PdfWord || value is PdfEnd) return null to lexer.at
        if (value !is Map<*, *>) return value to lexer.at
        val end = lexer.at
        if (lexer.next() != PdfWord("stream")) return value to end
        var start = lexer.at
        while (bytes.at(start) == ' '.code) start++
        if (bytes.at(start) == '\r'.code) start++
        if (bytes.at(start) == '\n'.code) start++
        return PdfStream(value, start, length(value, start), number, generation) to start
    }

    private fun length(
        facts: Map<*, *>,
        start: Long,
    ): Long {
        val said = get(facts["Length"]).asLong() ?: -1
        if (said >= 0 && start + said <= bytes.size && endsAt(start + said)) return said
        val end = endOf(start)
        if (end < 0) return if (said < 0) bytes.size - start else said.coerceAtMost(bytes.size - start)
        var length = end - start
        if (length > 0 && bytes.at(start + length - 1) == '\n'.code) length--
        if (length > 0 && bytes.at(start + length - 1) == '\r'.code) length--
        return length
    }

    private fun endsAt(place: Long): Boolean {
        var at = place
        while (at < place + 4 && PdfLexer.isSpace(bytes.at(at))) at++
        return isWord(at, "endstream")
    }

    private fun isWord(
        at: Long,
        word: String,
    ) = word.indices.all { bytes.at(at + it) == word[it].code }

    /** Where the next "endstream" stands, or -1. */
    fun endOf(start: Long): Long {
        if (start >= noEndAfter) return -1
        var at = start
        val last = if (noEndAfter < bytes.size) noEndAfter + 9 else bytes.size
        while (at < last) {
            if (searches-- <= 0) return -1
            if (bytes.at(at) == 'e'.code && isWord(at, "endstream")) return at
            at++
        }
        noEndAfter = start
        return -1
    }

    // Streams

    /** Its bytes as they are packed, but not locked. */
    fun raw(stream: PdfStream): InputStream {
        val from = PartInput(bytes, stream.start, stream.length)
        if (stream.facts["Type"].asName() == "XRef") return from
        return lock?.stream(from, stream, cryptName(stream)) ?: from
    }

    private fun cryptName(stream: PdfStream): String? {
        val (name, facts) = filters(stream).firstOrNull() ?: return null
        return if (name == "Crypt") get(facts["Name"]).asName() ?: "Identity" else null
    }

    private fun filters(stream: PdfStream): List<Pair<String, Map<*, *>>> {
        val names = all(stream.facts["Filter"])
        val facts = all(stream.facts["DecodeParms"])
        if (names.size > MOST_FILTERS) fault("packed too often")
        return names.mapIndexedNotNull { at, one ->
            one.asName()?.let { name ->
                name to (facts.getOrNull(at) as? Map<*, *>)?.mapValues { get(it.value) }.orEmpty()
            }
        }
    }

    private fun all(value: Any?): List<Any?> = get(value).let { if (it is List<*>) it.map(::get) else listOf(it) }

    /** Its bytes as they are meant. */
    fun open(stream: PdfStream): InputStream =
        filters(stream).fold(raw(stream)) { from, (name, facts) ->
            if (name == "Crypt") from else PdfFilters.open(from, name, facts)
        }

    fun unpack(
        stream: PdfStream,
        most: Int,
    ): ByteArray {
        val out = ByteArrayOutputStream()
        val part = ByteArray(16 * 1024)
        open(stream).use { from ->
            while (true) {
                val count = from.read(part)
                if (count <= 0) return out.toByteArray()
                if (out.size() + count > most) fault("too large")
                out.write(part, 0, count)
            }
        }
    }

    // Objects in objects (7.5.7)

    private class Pack(
        private val bytes: ByteArray,
        private val places: Map<Int, Int>,
    ) {
        val size get() = bytes.size.toLong() + places.size * ENTRY
        val numbers get() = places.keys

        fun read(number: Int): Pair<Any?, Long> {
            val place = places[number] ?: fault("not in there")
            val lexer = PdfLexer(HeldBytes(bytes), place.toLong())
            val value = lexer.next()
            return value.takeUnless { it is PdfWord || it is PdfEnd } to lexer.at - place
        }
    }

    private fun pack(holder: Int): Pack {
        packs[holder]?.let { return it }
        val stream = get(PdfRef(holder)) as? PdfStream ?: fault("no pack")
        val first = get(stream.facts["First"]).asInt() ?: fault("no pack")
        val count = get(stream.facts["N"]).asInt() ?: fault("no pack")
        val all = unpack(stream, MOST_PACKED.toInt())
        val lexer = PdfLexer(HeldBytes(all), refs = false)
        val places = HashMap<Int, Int>()
        for (one in 0 until count) {
            val number = lexer.next().asInt() ?: break
            val place = lexer.next().asInt() ?: break
            if (place >= 0 && first >= 0 && place <= all.size - first) places.putIfAbsent(number, first + place)
        }
        return Pack(all, places).also { packs.put(holder, it, it.size) }
    }

    fun packed(holder: Int): Set<Int> = pack(holder).numbers

    /** What was read last, as long as it is not too much together. */
    private class Kept<T : Any>(
        private val most: Long,
    ) {
        private val all = LinkedHashMap<Int, Pair<T, Long>>(16, 0.75f, true)
        private var size = 0L

        operator fun get(number: Int) = all[number]?.first

        fun put(
            number: Int,
            value: T,
            cost: Long,
        ) {
            val own = cost.coerceAtLeast(0) + LEAST
            all.put(number, value to own)?.let { size -= it.second }
            size += own
            val oldest = all.iterator()
            while (size > most && all.size > 1) {
                size -= oldest.next().value.second
                oldest.remove()
            }
        }

        fun clear() {
            all.clear()
            size = 0
        }

        private companion object {
            const val LEAST = 64
        }
    }

    private companion object {
        const val HEAD_MARK = "%PDF-"
        const val HEAD = 1024L
        const val SEARCH = 64L * 1024 * 1024
        const val MOST_STEPS = 32
        const val MOST_LOADING = 24
        const val MOST_FILTERS = 8
        const val MOST_HELD = 3L * 1024 * 1024
        const val MOST_PACKED = 24L * 1024 * 1024
        const val ENTRY = 48
        val NOTHING = Any()
    }
}
