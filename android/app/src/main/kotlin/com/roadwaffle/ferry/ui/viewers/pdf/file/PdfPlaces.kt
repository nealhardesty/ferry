package com.roadwaffle.ferry.ui.viewers.pdf.file

/** Finds the page that a link or a chapter leads to (ISO 32000-1, 12.3.2). */
internal class PdfPlaces(
    private val objects: PdfObjects,
    private val pages: PdfPageList,
) {
    /** A page, and how it is shown: what stands after the page in the document. */
    class Target(
        val page: Int,
        val look: List<Any?>,
    )

    private val root = objects.get(objects.trailer["Root"]) as? Map<*, *> ?: emptyMap<String, Any?>()
    private val names by lazy(::gather)

    /** Of a link or a chapter: where it leads, when that is in this document. */
    fun of(facts: Map<*, *>): Target? {
        objects.get(facts["Dest"])?.let { return find(it) }
        val action = objects.get(facts["A"]) as? Map<*, *> ?: return null
        return if (objects.get(action["S"]).asName() == "GoTo") find(action["D"]) else null
    }

    private fun find(at: Any?): Target? {
        var now = objects.get(at)
        // A name leads to a place, or to a dictionary that has it.
        repeat(MOST_STEPS) {
            now =
                when (val value = now) {
                    is List<*> -> return target(value)
                    is Map<*, *> -> objects.get(value["D"])
                    is PdfName, is PdfText -> objects.get(names[value.asKey()])
                    else -> return null
                }
        }
        return null
    }

    private fun target(place: List<*>): Target? {
        val page =
            when (val first = place.firstOrNull()) {
                is PdfRef -> pages.byNumber[first.number]

                // Not allowed here, and still written by some.
                is Long -> first.toInt().takeIf { first in 0 until pages.size }

                else -> null
            } ?: return null
        return Target(
            page,
            place.drop(1).take(MOST_NUMBERS).map(objects::get).map {
                it.takeIf {
                    it is Number ||
                        it is PdfName
                }
            },
        )
    }

    /** All names, from the old dictionary and the newer tree. */
    private fun gather(): Map<String, Any?> {
        val out = HashMap<String, Any?>()
        (objects.get(root["Dests"]) as? Map<*, *>)?.forEach { (key, value) -> out[key as String] = value }
        val seen = HashSet<Int>()
        val open = ArrayDeque<Any?>()
        open += (objects.get(root["Names"]) as? Map<*, *>)?.get("Dests")
        while (open.isNotEmpty() && out.size < MOST_NAMES) {
            val at = open.removeFirst()
            if (at is PdfRef && !seen.add(at.number)) continue
            val node = objects.get(at) as? Map<*, *> ?: continue
            (objects.get(node["Kids"]) as? List<*>)?.let { kids -> if (open.size < MOST_NAMES) open.addAll(kids) }
            val pairs = objects.get(node["Names"]) as? List<*> ?: continue
            for (one in 0 until pairs.size - 1 step 2) {
                objects.get(pairs[one]).asKey()?.let { out.putIfAbsent(it, pairs[one + 1]) }
            }
        }
        return out
    }

    private companion object {
        const val MOST_STEPS = 6
        const val MOST_NUMBERS = 6
        const val MOST_NAMES = 300_000
    }
}
