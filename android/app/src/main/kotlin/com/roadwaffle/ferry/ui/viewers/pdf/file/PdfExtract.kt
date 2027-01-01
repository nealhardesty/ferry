package com.roadwaffle.ferry.ui.viewers.pdf.file

import java.io.OutputStream

/**
 * Makes a document of some of the pages (SPEC §22.10), with what they need and nothing else: no scripts, no
 * actions, no attachments of the whole document, no list of chapters. Streams are copied as they are packed.
 */
internal class PdfExtract(
    private val objects: PdfObjects,
    private val pages: PdfPageList,
    private val chosen: List<Int>,
    into: OutputStream,
) {
    private val writer = PdfWriter(into, ::numberOf, objects::get)
    private val places = PdfPlaces(objects, pages)
    private val root = objects.get(objects.trailer["Root"]) as? Map<*, *> ?: emptyMap<String, Any?>()

    /** The numbers here of the objects that are taken along, by those they had. 0: it stays behind. */
    private val numbers = HashMap<Int, Int>()

    /** Those that are still to be written. */
    private val waiting = ArrayDeque<Int>()
    private val made = ArrayList<Int>()
    private val fields = ArrayList<MadeRef>()

    private class Note(
        val number: Int,
        val at: Any?,
    )

    /** An object that is needed gets a number, and its turn. Pages do not: only the chosen ones are there. */
    private fun numberOf(ref: PdfRef): Int {
        numbers[ref.number]?.let { return it }
        if (ref.number in pages.nodes || ref.number in pages.byNumber || ref == objects.trailer["Root"]) return 0
        if (objects.get(ref) == null) return 0
        return writer.reserve().also {
            numbers[ref.number] = it
            waiting += ref.number
        }
    }

    fun write() {
        if (chosen.isEmpty() || chosen.any { it !in 0 until pages.size }) fault("no such page")
        val root = writer.reserve()
        val tree = writer.reserve()
        for (page in chosen) {
            val number = writer.reserve()
            made += number
            pages.number(page)?.let { numbers.putIfAbsent(it, number) }
        }
        // All of them first: one may speak of another.
        val notes = chosen.map(::notes)
        chosen.forEachIndexed { at, page -> write(page, made[at], tree, notes[at]) }
        drain()
        val form = form()
        drain()
        val layers = layers()
        drain()
        writer.value(
            tree,
            made(
                mapOf(
                    "Type" to PdfName("Pages"),
                    "Count" to made.size.toLong(),
                    "Kids" to made.map(::MadeRef),
                ),
            ),
        )
        val facts =
            mapOf(
                "Type" to PdfName("Catalog"),
                "Pages" to MadeRef(tree),
                "Lang" to objects.get(this.root["Lang"]) as? PdfText,
                "AcroForm" to form,
                "OCProperties" to layers,
            )
        writer.value(root, made(facts))
        writer.finish(root)
    }

    private fun made(facts: Map<String, Any?>) = MadeFacts(facts)

    private fun drain() {
        while (waiting.isNotEmpty()) {
            val old = waiting.removeFirst()
            val number = numbers.getValue(old)
            when (val value = objects.get(PdfRef(old))) {
                is PdfStream -> stream(number, value)
                else -> writer.value(number, value)
            }
        }
    }

    private fun stream(
        number: Int,
        stream: PdfStream,
    ) {
        val facts =
            stream.facts.entries
                .filter { it.key !in LEFT }
                .associate { it.key as String to it.value }
                .toMutableMap()
        // It is not locked any more, so the filter that said how it was goes.
        val names = objects.get(facts["Filter"]).let { if (it is List<*>) it.map(objects::get) else listOf(it) }
        if (names.firstOrNull().asName() == "Crypt") {
            facts["Filter"] = names.drop(1)
            facts["DecodeParms"] = (objects.get(facts["DecodeParms"]) as? List<*>)?.drop(1)
        }
        writer.stream(number, facts, objects.raw(stream))
    }

    // Pages

    private fun write(
        page: Int,
        number: Int,
        tree: Int,
        notes: List<Note>,
    ) {
        val facts = pages.facts(page)
        val out = linkedMapOf<String, Any?>("Type" to PdfName("Page"), "Parent" to MadeRef(tree))
        for (key in TAKEN) out[key] = facts[key]
        if (objects.get(facts["MediaBox"]) !is List<*>) out["MediaBox"] = listOf(0L, 0L, 612L, 792L)
        out["Resources"] = things(page, facts)
        if (notes.isNotEmpty()) out["Annots"] = notes.map { MadeRef(it.number) }
        writer.value(number, made(out))
        for (note in notes) writer.value(note.number, note(note, number)?.let(::made))
        drain()
    }

    /** Only what the page itself uses: many documents have one list for all pages, with every picture in it. */
    private fun things(
        page: Int,
        facts: Map<*, *>,
    ): Any {
        val things = objects.get(facts["Resources"]) as? Map<*, *> ?: return made(emptyMap())
        val lists = listOf("XObject", "Font").associateWith { objects.get(things[it]) as? Map<*, *> }
        val uses = if (lists.values.sumOf { it?.size ?: 0 } > 1) PdfDrawing(objects, pages, page).uses() else null
        if (uses == null) return facts["Resources"] ?: things
        val own = things.entries.associate { it.key as String to it.value }.toMutableMap()
        for ((kind, all) in lists) {
            if (all !=
                null
            ) {
                own[kind] = made(all.entries.filter { it.key in uses }.associate { it.key as String to it.value })
            }
        }
        return made(own)
    }

    // What lies on the pages (ISO 32000-1, 12.5)

    private fun notes(page: Int): List<Note> {
        val all = objects.get(pages.facts(page)["Annots"]) as? List<*> ?: return emptyList()
        return all.mapNotNull { at ->
            val facts = objects.get(at) as? Map<*, *>
            val stays = facts != null && isTaken(facts)
            if (stays) {
                val note = Note(writer.reserve(), at)
                if (at is PdfRef) numbers.putIfAbsent(at.number, note.number)
                if (kind(facts) == "Widget") fields += MadeRef(note.number)
                note
            } else {
                if (at is PdfRef) numbers.putIfAbsent(at.number, 0)
                null
            }
        }
    }

    private fun kind(facts: Map<*, *>) = objects.get(facts["Subtype"]).asName()

    private fun isTaken(facts: Map<*, *>) =
        when (kind(facts)) {
            "Link" -> link(facts) != null
            in PLAYED -> false
            else -> true
        }

    /** Where a link leads in the new document, or out of it. Null where it would lead nowhere. */
    private fun link(facts: Map<*, *>): Pair<String, Any>? {
        places.of(facts)?.let { target ->
            val at = chosen.indexOf(target.page)
            if (at < 0) return null
            val place = listOf(MadeRef(made[at])) + target.look.ifEmpty { listOf(PdfName("Fit")) }
            // Not as a bare place: Android's renderer knows only links that are an action (tried on Android 17).
            return "A" to made(mapOf("S" to PdfName("GoTo"), "D" to place))
        }
        if (objects.get(facts["Dest"]) != null) return null
        val action = objects.get(facts["A"]) as? Map<*, *> ?: return null
        if (objects.get(action["S"]).asName() != "URI") return null
        val address = objects.get(action["URI"]) as? PdfText ?: return null
        val scheme =
            address
                .asKey()
                .orEmpty()
                .trim()
                .substringBefore(':', "")
                .lowercase()
        if (scheme.isNotEmpty() && scheme !in SCHEMES) return null
        return "A" to made(mapOf("S" to PdfName("URI"), "URI" to address))
    }

    private fun note(
        note: Note,
        page: Int,
    ): Map<String, Any?>? {
        val facts = objects.get(note.at) as? Map<*, *> ?: return null
        val out =
            facts.entries
                .filter { it.key !in NOT_TAKEN }
                .associate { it.key as String to it.value }
                .toMutableMap()
        out["P"] = MadeRef(page)
        when (kind(facts)) {
            "Link" -> link(facts)?.let { (key, value) -> out[key] = value }
            "Widget" -> field(facts, out)
        }
        return out
    }

    // Forms (12.7). Each box on a page becomes a field of its own: what stands above it is not taken along.

    private fun field(
        facts: Map<*, *>,
        out: MutableMap<String, Any?>,
    ) {
        val names = ArrayList<String>()
        var now: Map<*, *>? = facts
        var steps = 0
        while (now != null && steps++ < MOST_STEPS) {
            (objects.get(now["T"]) as? PdfText)?.let { names.add(0, it.words()) }
            for (key in FIELD) if (out[key] == null) now[key]?.let { out[key] = it }
            now = objects.get(now["Parent"]) as? Map<*, *>
        }
        out -= "Parent"
        out -= "Kids"
        val name = names.joinToString(".")
        if (name.isNotEmpty()) out["T"] = PdfText(byteArrayOf(-2, -1) + name.toByteArray(Charsets.UTF_16BE))
        // A signature is for the whole document it was made for. What it looks like stays.
        if (objects.get(out["FT"]).asName() == "Sig") out -= "V"
    }

    private fun form(): Any? {
        if (fields.isEmpty()) return null
        val old = objects.get(root["AcroForm"]) as? Map<*, *> ?: emptyMap<String, Any?>()
        return written(
            mapOf("Fields" to fields) + listOf("DR", "DA", "Q", "NeedAppearances").associateWith { old[it] },
        )
    }

    // Layers (8.11): what is hidden in the document must not show in the new one.

    private fun layers(): Any? {
        val old = objects.get(root["OCProperties"]) as? Map<*, *> ?: return null

        fun taken(value: Any?) =
            (
                objects.get(
                    value,
                ) as? List<*>
            ).orEmpty().filterIsInstance<PdfRef>().filter { (numbers[it.number] ?: 0) > 0 }
        val all = taken(old["OCGs"])
        if (all.isEmpty()) return null
        val plan = objects.get(old["D"]) as? Map<*, *> ?: emptyMap<String, Any?>()
        val own =
            mapOf(
                "BaseState" to objects.get(plan["BaseState"]) as? PdfName,
                "ON" to taken(plan["ON"]),
                "OFF" to taken(plan["OFF"]),
                "Order" to all,
            )
        return written(mapOf("OCGs" to all, "D" to made(own)))
    }

    /** Written at once, so that what it needs is known before the end. */
    private fun written(facts: Map<String, Any?>): MadeRef =
        MadeRef(writer.reserve().also { writer.value(it, made(facts)) })

    private companion object {
        const val MOST_STEPS = 32

        /** Of a page; the rest is for the document it was in. */
        val TAKEN =
            listOf(
                "MediaBox",
                "CropBox",
                "BleedBox",
                "TrimBox",
                "ArtBox",
                "Rotate",
                "UserUnit",
                "Contents",
                "Group",
                "Tabs",
            )

        /** Of a stream: how long it is, and what apps keep there for themselves. */
        val LEFT =
            setOf(
                "Length",
                "F",
                "FFilter",
                "FDecodeParms",
                "DL",
                "PieceInfo",
                "Metadata",
                "StructParent",
                "StructParents",
                "OPI",
            )
        val NOT_TAKEN = setOf("A", "AA", "PA", "Dest", "P", "StructParent")
        val PLAYED = setOf("Screen", "Movie", "Sound", "RichMedia", "3D")
        val FIELD = listOf("FT", "Ff", "V", "DV", "DA", "Q", "DS", "RV", "Opt", "MaxLen", "I", "TI")
        val SCHEMES = setOf("http", "https", "mailto", "tel", "ftp")
    }
}
