package com.roadwaffle.ferry.ui.viewers.pdf.file

/** The table of contents (ISO 32000-1, 12.3.3). */
internal class PdfOutline(
    private val objects: PdfObjects,
    pages: PdfPageList,
) {
    private val places = PdfPlaces(objects, pages)

    private class Found(
        val title: String,
        val page: Int?,
        val level: Int,
    )

    fun chapters(): List<Chapter> {
        val root = objects.get(objects.trailer["Root"]) as? Map<*, *> ?: return emptyList()
        val top = objects.get(root["Outlines"]) as? Map<*, *> ?: return emptyList()
        val found = ArrayList<Found>()
        val seen = HashSet<Any?>()
        // What is still to be read, the next one last: the one beside a chapter waits for those inside it.
        val open = arrayListOf(top["First"] to 0)
        while (open.isNotEmpty() && found.size < MOST) {
            val (at, level) = open.removeAt(open.lastIndex)
            if (at !is PdfRef || !seen.add(at)) continue
            val item = objects.get(at) as? Map<*, *> ?: continue
            val title = (objects.get(item["Title"]) as? PdfText)?.words().orEmpty().take(LONGEST)
            if (title.isNotEmpty()) found += Found(title, places.of(item)?.page, level)
            open += item["Next"] to level
            if (level < DEEPEST) open += item["First"] to if (title.isEmpty()) level else level + 1
        }
        return placed(found)
    }

    /** A chapter that leads nowhere itself, as a mere heading, begins where the first one inside it does. */
    private fun placed(found: List<Found>): List<Chapter> {
        val out = ArrayDeque<Chapter>()
        // For each level the page of the nearest chapter below, as long as it is inside the one at hand.
        val inside = arrayOfNulls<Int>(DEEPEST + 3)
        for (one in found.asReversed()) {
            val page = one.page ?: inside[one.level + 1]
            inside.fill(null, one.level + 1)
            if (page == null) continue
            inside[one.level] = page
            out.addFirst(Chapter(one.title, page, one.level))
        }
        return out
    }

    private companion object {
        const val MOST = 20_000
        const val DEEPEST = 32
        const val LONGEST = 500
    }
}
