package com.roadwaffle.ferry.ui.viewers.pdf

/** Some of a document's pages, by their numbers. */
internal object PdfPageRange {
    /**
     * "3, 8–12" as pages counted from 0, in the order given and each once; null when it says something else, or a
     * page that is not there.
     */
    fun pages(
        text: String,
        count: Int,
    ): List<Int>? {
        val pages = LinkedHashSet<Int>()
        for (part in text.split(',', ';', '،', '、').filter(String::isNotBlank)) {
            val ends = part.split('-', '–', '—').map { it.trim().toIntOrNull() ?: return null }
            if (ends.size > 2 || ends.first() < 1 || ends.last() !in ends.first()..count) return null
            for (page in ends.first()..ends.last()) pages += page - 1
        }
        return pages.toList().ifEmpty { null }
    }

    fun words(pages: List<Int>): String {
        val first = pages.firstOrNull() ?: return ""
        return if (first == pages.last()) "${first + 1}" else "${first + 1}–${pages.last() + 1}"
    }

    /** "Report p3–5", for a new document out of "Report.pdf". */
    fun name(
        document: String,
        pages: List<Int>,
    ) = (if (document.endsWith(".pdf", ignoreCase = true)) document.dropLast(4) else document) + " p" + words(pages)

    /** The name of the file, or null where it cannot be one. */
    fun file(typed: String): String? {
        val name = typed.trim()
        if (name.isEmpty() || '/' in name || name.trim('.').isEmpty()) return null
        return if (name.endsWith(".pdf", ignoreCase = true)) name else "$name.pdf"
    }
}
