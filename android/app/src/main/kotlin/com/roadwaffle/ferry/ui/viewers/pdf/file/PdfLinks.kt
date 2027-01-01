package com.roadwaffle.ferry.ui.viewers.pdf.file

/** The links that lie on a page (ISO 32000-1, 12.5.6.5). */
internal class PdfLinks(
    private val objects: PdfObjects,
    private val pages: PdfPageList,
) {
    private val places = PdfPlaces(objects, pages)

    fun on(page: Int): List<PageLink> {
        val drawing = PdfDrawing(objects, pages, page)
        val notes = objects.get(pages.facts(page)["Annots"]) as? List<*> ?: return emptyList()
        return notes.take(MOST).mapNotNull { at ->
            val facts = objects.get(at) as? Map<*, *> ?: return@mapNotNull null
            if (objects.get(facts["Subtype"]).asName() != "Link") return@mapNotNull null
            val corners = (objects.get(facts["Rect"]) as? List<*>)?.map(objects::get)
            val box = Place.of(corners)?.let(drawing::shown) ?: return@mapNotNull null
            val target = places.of(facts)
            if (target != null) {
                PageLink(box, target.page, down(target), null)
            } else {
                address(facts)?.let { PageLink(box, null, null, it) }
            }
        }
    }

    private fun address(facts: Map<*, *>): String? {
        val action = objects.get(facts["A"]) as? Map<*, *> ?: return null
        if (objects.get(action["S"]).asName() != "URI") return null
        return (objects.get(action["URI"]) as? PdfText)?.words()?.ifEmpty { null }
    }

    /** Only two kinds of place say where on the page (12.3.2.2). */
    private fun down(target: PdfPlaces.Target): Float? {
        val numbers = target.look.drop(1).map { (it as? Number)?.toDouble() }
        val (x, y) =
            when (target.look.firstOrNull().asName()) {
                "XYZ" -> numbers.getOrNull(0) to numbers.getOrNull(1)
                "FitH", "FitBH" -> null to numbers.getOrNull(0)
                else -> return null
            }
        return PdfDrawing(objects, pages, target.page).down(x ?: 0.0, y ?: return null)
    }

    private companion object {
        const val MOST = 10_000
    }
}
