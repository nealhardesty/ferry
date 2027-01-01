package com.roadwaffle.ferry.ui.viewers.pdf.file

import androidx.compose.ui.geometry.Rect
import java.io.File
import java.io.OutputStream

/** A chapter of a document's own table of contents. Pages and levels count from 0. */
internal data class Chapter(
    val title: String,
    val page: Int,
    val level: Int,
)

/**
 * What a PDF holds and Android's renderer does not say: its table of contents, where its pictures stand, and its
 * pages as they are, to make a new document of some. Read from the file by Ferry itself, as ISO 32000 describes it,
 * and never changed. Nothing in it is run.
 *
 * Every call reads the file: not on the main thread.
 */
internal interface PdfFile : AutoCloseable {
    /** In the order they are listed. Empty where the document has none, or where it cannot be read. */
    fun chapters(): List<Chapter>

    /**
     * Where the pictures of a page stand, in points from the top left of the page as the renderer draws it. Null
     * where that cannot be told.
     */
    fun pictures(page: Int): List<Rect>?

    /** Writes a new document with these pages, in this order. */
    fun extract(
        pages: List<Int>,
        into: OutputStream,
    )

    companion object {
        /** @return null where the file cannot be read by this; the renderer may still draw it. */
        fun open(
            file: File,
            password: String?,
        ): PdfFile? = null
    }
}
