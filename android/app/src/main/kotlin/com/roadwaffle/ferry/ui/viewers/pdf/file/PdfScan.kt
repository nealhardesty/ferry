package com.roadwaffle.ferry.ui.viewers.pdf.file

/** Looks through the whole file for its objects, where no list says where they are. The last of a number counts. */
internal class PdfScan(
    private val bytes: FileBytes,
    private val objects: PdfObjects,
) {
    val table = PdfTable()
    var trailer: Map<*, *> = emptyMap<String, Any?>()
        private set

    /** Whether the objects that are packed in others were taken in. */
    var isPacked = false
        private set
    private val packs = ArrayList<Pair<Int, Long>>()
    private var root: PdfRef? = null

    /** A file that is made to be slow has objects in objects in objects: from then on only their places are noted. */
    private var effort = bytes.size * 4 + LEAST

    init {
        look()
    }

    private fun look() {
        var at = 0L
        while (at < bytes.size) {
            at =
                when (bytes.at(at)) {
                    'o'.code -> if (isWord(at, "obj")) objectAt(at) else at + 1
                    't'.code -> if (isWord(at, "trailer")) trailerAt(at) else at + 1
                    else -> at + 1
                }
        }
    }

    private fun isWord(
        at: Long,
        word: String,
    ) = word.indices.all { bytes.at(at + it) == word[it].code }

    /** Takes in the object whose "obj" stands at [at]. Returns where to go on. */
    private fun objectAt(at: Long): Long {
        val next = at + 3
        var place = at

        fun back(what: (Int) -> Boolean): Long {
            val end = place
            while (place > 0 && end - place < 12 && what(bytes.at(place - 1))) place--
            return end - place
        }
        val isDigit = { byte: Int -> byte in '0'.code..'9'.code }
        back(PdfLexer::isSpace)
        if (back(isDigit) == 0L || back(PdfLexer::isSpace) == 0L || back(isDigit) == 0L) return next
        val number = PdfLexer(bytes, place, refs = false).next().asInt() ?: return next
        if (number !in 1..PdfTable.MOST) return next
        table.put(number, place)
        if (effort <= 0) return next
        // The strings are left locked: nobody reads them here.
        val lexer = PdfLexer(bytes, next)
        return try {
            val value = lexer.next()
            if (value !is Map<*, *>) return lexer.at.takeUnless { value is PdfWord } ?: next
            val end = lexer.at
            if (value["Type"].asName() == "Catalog") root = PdfRef(number)
            if (lexer.next() == PdfWord("stream")) stream(number, place, value, lexer.at) else end
        } catch (_: PdfFault) {
            next
        } finally {
            effort -= lexer.at - next
        }
    }

    private fun stream(
        number: Int,
        place: Long,
        facts: Map<*, *>,
        start: Long,
    ): Long {
        when (facts["Type"].asName()) {
            "ObjStm" -> packs += number to place
            "XRef" -> take(facts)
        }
        // What stands in a stream may look like objects, as in a PDF that is attached to this one.
        val said = facts["Length"].asLong() ?: -1
        val end = start + said
        if (said >= 0 && end <= bytes.size && (0..4).any { isWord(end + it, "endstream") }) return end
        return objects.endOf(start).takeIf { it >= 0 } ?: start
    }

    private fun trailerAt(at: Long): Long {
        val lexer = PdfLexer(bytes, at + 7)
        return try {
            (lexer.next() as? Map<*, *>)?.let(::take)
            lexer.at
        } catch (_: PdfFault) {
            at + 7
        }
    }

    private fun take(facts: Map<*, *>) {
        if (facts["Root"] is PdfRef) {
            trailer =
                (trailer.keys + facts.keys).filter { it in WANTED }.associateWith { facts[it] ?: trailer[it] }
        }
    }

    /** Takes in what is packed in other objects; the document has to be unlocked for it. */
    fun unpack() {
        if (isPacked) return
        isPacked = true
        for ((holder, place) in packs) {
            if (table.place(holder) != place) continue
            val inside =
                try {
                    objects.packed(holder)
                } catch (_: PdfFault) {
                    continue
                }
            for (number in inside) if (number > 0 && table.place(number) < place) table.pack(number, holder)
        }
    }

    /** The catalog of a document whose trailer is lost. */
    fun findRoot(): PdfRef? {
        root?.let { return it }
        for ((holder, place) in packs) {
            if (table.place(holder) != place) continue
            val inside =
                try {
                    objects.packed(holder)
                } catch (_: PdfFault) {
                    continue
                }
            inside
                .firstOrNull { (objects.get(PdfRef(it)) as? Map<*, *>)?.get("Type").asName() == "Catalog" }
                ?.let { return PdfRef(it) }
        }
        return null
    }

    private companion object {
        val WANTED = setOf("Root", "Encrypt", "ID")
        const val LEAST = 1024L * 1024
    }
}
