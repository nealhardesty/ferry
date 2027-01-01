package com.roadwaffle.ferry.ui.viewers.pdf.file

/** What a page takes over from the nodes above it (ISO 32000-1, 7.7.3.4). */
internal val INHERITED = listOf("Resources", "MediaBox", "CropBox", "Rotate")

/** The pages in their order, out of the tree they stand in. */
internal class PdfPageList(
    private val objects: PdfObjects,
) {
    private class Leaf(
        /** Where it stands: an object by its number, or nowhere of its own. */
        val at: Any?,
        val above: Map<String, Any?>,
    )

    private var leaves = emptyList<Leaf>()

    /** The nodes over the pages, by their numbers. */
    val nodes = HashSet<Int>()

    /** Which page an object is. */
    val byNumber = HashMap<Int, Int>()
    val size get() = leaves.size

    init {
        gather()
        if (leaves.isEmpty() && objects.startAgain()) gather()
        if (leaves.isEmpty()) fault("no pages")
        leaves.forEachIndexed { page, leaf -> (leaf.at as? PdfRef)?.let { byNumber.putIfAbsent(it.number, page) } }
    }

    private class Node(
        val kids: List<*>,
        val above: Map<String, Any?>,
    ) {
        var next = 0
    }

    private fun gather() {
        nodes.clear()
        val found = ArrayList<Leaf>()
        val path = ArrayList<Node>()

        fun visit(
            at: Any?,
            above: Map<String, Any?>,
        ) {
            val facts = objects.get(at) as? Map<*, *>
            val kids = facts?.get("Kids")?.let(objects::get) as? List<*>
            if (facts != null && kids != null && facts["Type"].let(objects::get).asName() != "Page") {
                // A node that stands in the tree twice would be a ring, or a tree that never ends.
                if ((at is PdfRef && !nodes.add(at.number)) || path.size >= DEEPEST) return
                val own = INHERITED.mapNotNull { key -> facts[key]?.let { key to it } }
                path += Node(kids, if (own.isEmpty()) above else above + own)
            } else if (found.size < MOST) {
                // One that is missing still counts: the renderer counts it too.
                found += Leaf(at, above)
            }
        }
        val root = (objects.get(objects.trailer["Root"]) as? Map<*, *>)?.get("Pages")
        visit(root, emptyMap())
        if (path.isEmpty() && objects
                .get(root)
                .asFacts()
                ?.get("Type")
                .asName() != "Page"
        ) {
            found.clear()
        }
        while (path.isNotEmpty()) {
            val node = path.last()
            if (node.next >= node.kids.size ||
                found.size >= MOST
            ) {
                path.removeAt(path.lastIndex)
            } else {
                visit(node.kids[node.next++], node.above)
            }
        }
        leaves = found
    }

    fun number(page: Int) = (leaves[page].at as? PdfRef)?.number

    /** The facts of a page, with what it takes over. */
    fun facts(page: Int): Map<*, *> {
        val leaf = leaves.getOrNull(page) ?: fault("no such page")
        val own = objects.get(leaf.at) as? Map<*, *> ?: return leaf.above
        return leaf.above + own.entries.filter { it.value != null }.associate { it.key as String to it.value }
    }

    private companion object {
        const val DEEPEST = 200
        const val MOST = 1_000_000
    }
}
