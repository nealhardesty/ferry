package com.roadwaffle.ferry.ui.viewers.pdf.file

import androidx.compose.ui.geometry.Rect
import java.io.File
import java.io.IOException
import java.io.OutputStream

/** A chapter of a document's own table of contents. Pages and levels count from 0. */
internal data class Chapter(
    val title: String,
    val page: Int,
    val level: Int,
)

/** A place to tap on a page, in points as [PdfFile.pictures] gives them: it leads to a page, or out of the document. */
internal data class PageLink(
    val at: Rect,
    val page: Int?,
    /** How far down that page, in points from its top, where the link says so. */
    val down: Float?,
    val address: String?,
)

/** What a document's author allows with it. */
internal data class PdfRights(
    val copy: Boolean,
    val print: Boolean,
    /** Whether its pages may be put together anew. */
    val assemble: Boolean,
) {
    companion object {
        val ALL = PdfRights(copy = true, print = true, assemble = true)
    }
}

/**
 * What a PDF holds and Android's renderer does not say: its table of contents, where its pictures stand, and its
 * pages as they are, to make a new document of some. Read from the file by Ferry itself, as ISO 32000 describes it,
 * and never changed. Nothing in it is run.
 *
 * Every call reads the file: not on the main thread. One call waits for another; [close] does not, and ends one
 * that is under way.
 */
internal interface PdfFile : AutoCloseable {
    /** How many pages it has. Where the renderer counts otherwise, the file is damaged: a number then says nothing. */
    val count: Int

    val rights: PdfRights

    /** In the order they are listed. Empty where the document has none, or where it cannot be read. */
    fun chapters(): List<Chapter>

    /**
     * Where the pictures of a page stand, in points from the top left of the page as the renderer draws it. Null
     * where that cannot be told. A mask that is filled with a color is print, and not among them; each is given by
     * the upright box round it, and only as far as it is seen on the page.
     */
    fun pictures(page: Int): List<Rect>?

    /**
     * The links of a page, the one on top last. The renderer leaves out those that name their place and no action,
     * and older Androids say nothing of any.
     */
    fun links(page: Int): List<PageLink>

    /**
     * Writes a new document with these pages, in this order, without a password. A link among them leads to its page;
     * one to a page that is left out goes, and so does every action but a link out of the document.
     *
     * @throws IOException when it cannot be written, or the thread is interrupted meanwhile.
     */
    fun extract(
        pages: List<Int>,
        into: OutputStream,
    )

    companion object {
        /** @return null where the file cannot be read by this; the renderer may still draw it. */
        fun open(
            file: File,
            password: String?,
        ): PdfFile? {
            val bytes =
                try {
                    FileBytes(file)
                } catch (_: IOException) {
                    return null
                }
            return try {
                ReadPdf(bytes, password)
            } catch (_: Exception) {
                bytes.close()
                null
            }
        }
    }
}

private class ReadPdf(
    private val bytes: FileBytes,
    password: String?,
) : PdfFile {
    private val objects = PdfObjects(bytes, password)
    private val pages = PdfPageList(objects)

    override val count = pages.size
    override val rights = objects.lock?.rights ?: PdfRights.ALL

    @Synchronized
    override fun chapters() =
        try {
            PdfOutline(objects, pages).chapters()
        } catch (_: Exception) {
            emptyList()
        }

    @Synchronized
    override fun pictures(page: Int) =
        try {
            PdfDrawing(objects, pages, page).pictures()
        } catch (_: Exception) {
            null
        }

    @Synchronized
    override fun links(page: Int) =
        try {
            PdfLinks(objects, pages).on(page)
        } catch (_: Exception) {
            emptyList()
        }

    @Synchronized
    override fun extract(
        pages: List<Int>,
        into: OutputStream,
    ) = try {
        PdfExtract(objects, this.pages, pages, into).write()
    } catch (own: IOException) {
        throw own
    } catch (broken: Exception) {
        throw IOException(broken.message, broken)
    }

    override fun close() = bytes.close()
}
