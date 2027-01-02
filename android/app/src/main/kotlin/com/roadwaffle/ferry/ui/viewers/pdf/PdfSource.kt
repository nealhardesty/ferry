package com.roadwaffle.ferry.ui.viewers.pdf

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.pdf.LoadParams
import android.graphics.pdf.PdfRenderer
import android.graphics.pdf.PdfRendererPreV
import android.graphics.pdf.RenderParams
import android.graphics.pdf.content.PdfPageGotoLinkContent
import android.graphics.pdf.content.PdfPageLinkContent
import android.graphics.pdf.models.selection.PageSelection
import android.graphics.pdf.models.selection.SelectionBoundary
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.ext.SdkExtensions
import androidx.annotation.RequiresApi
import androidx.annotation.RequiresExtension
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.core.graphics.createBitmap
import com.roadwaffle.ferry.ui.viewers.pdf.words.LetterPlaces
import com.roadwaffle.ferry.ui.viewers.pdf.words.PageLetters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

/** It asks for a password. */
internal class PdfLocked(
    /** Whether this Android can give it one. */
    val canUnlock: Boolean,
) : Exception()

/** A place to tap: it leads to a page of the document, or out of it. */
internal class PdfLink(
    val at: List<Rect>,
    val page: Int?,
    val uri: Uri?,
    /** How far down that page, in points from its top, where that is known. */
    val down: Float? = null,
)

/** One page, held open for as long as it takes. */
internal interface PdfSheet : AutoCloseable {
    val size: Size

    fun render(
        into: Bitmap,
        with: Matrix,
    )

    /** All its words, as the system gives them. Null where this Android gives none. */
    fun words(): String? = null

    /** The same with the place of every letter, which takes some milliseconds more. */
    fun letters(): PageLetters? = null

    fun links(): List<PdfLink> = emptyList()
}

/**
 * The system's renderer, which holds one page open at a time. It draws on every Android. Search, links and passwords
 * came with Android 15, and to Android 12 to 14 with a system update (SPEC §27, 2026-12-30).
 */
internal class PdfSource private constructor(
    private val renderer: AutoCloseable,
    val count: Int,
    /** Whether its text can be searched and its links followed. */
    val reads: Boolean,
    private val sheet: (Int) -> PdfSheet,
) {
    private val one = Mutex()
    private var closed = false

    suspend fun <T> page(
        index: Int,
        work: (PdfSheet) -> T,
    ): T? =
        withContext(Dispatchers.IO) {
            one.withLock { if (closed) null else sheet(index).use(work) }
        }

    /** A part of a page, given in the page's points, as large as asked. */
    suspend fun draw(
        index: Int,
        part: Rect,
        width: Int,
        height: Int,
    ): Bitmap? =
        page(index) { sheet ->
            createBitmap(width.coerceAtLeast(1), height.coerceAtLeast(1)).also {
                it.eraseColor(Color.WHITE)
                val fit = Matrix()
                fit.setTranslate(-part.left, -part.top)
                fit.postScale(it.width / part.width, it.height / part.height)
                sheet.render(it, fit)
            }
        }

    suspend fun close() =
        withContext(Dispatchers.IO) {
            one.withLock {
                if (!closed) renderer.close()
                closed = true
            }
        }

    companion object {
        /** @throws PdfLocked when it asks for a password, or that was not it. */
        suspend fun open(
            file: File,
            password: String?,
        ): PdfSource =
            withContext(Dispatchers.IO) {
                val at = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
                val now = Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM
                val updated = SdkExtensions.getExtensionVersion(Build.VERSION_CODES.S) >= UPDATE
                try {
                    when {
                        now -> ofNow(at, password)
                        updated -> ofUpdate(at, password)
                        else -> ofOld(at)
                    }
                } catch (_: SecurityException) {
                    at.close()
                    throw PdfLocked(now || updated)
                } catch (error: Exception) {
                    at.close()
                    throw error
                }
            }

        private const val UPDATE = 13

        private fun ofOld(at: ParcelFileDescriptor): PdfSource {
            val renderer = PdfRenderer(at)
            return PdfSource(renderer, renderer.pageCount, reads = false) { index ->
                val page = renderer.openPage(index)
                object : PdfSheet, AutoCloseable by page {
                    override val size = Size(page.width.toFloat(), page.height.toFloat())

                    override fun render(
                        into: Bitmap,
                        with: Matrix,
                    ) = page.render(into, null, with, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                }
            }
        }

        @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
        private fun ofNow(
            at: ParcelFileDescriptor,
            password: String?,
        ): PdfSource {
            val renderer = PdfRenderer(at, LoadParams.Builder().apply { password?.let(::setPassword) }.build())
            return PdfSource(renderer, renderer.pageCount, reads = true) { index ->
                val page = renderer.openPage(index)
                object : PdfSheet, AutoCloseable by page {
                    override val size = Size(page.width.toFloat(), page.height.toFloat())

                    override fun render(
                        into: Bitmap,
                        with: Matrix,
                    ) = page.render(
                        into,
                        null,
                        with,
                        RenderParams.Builder(RenderParams.RENDER_MODE_FOR_DISPLAY).build(),
                    )

                    override fun words() = page.textContents.joinToString("") { it.text }

                    override fun letters() = letters(words(), size, page::selectContent)

                    override fun links() = links(page.gotoLinks, page.linkContents)
                }
            }
        }

        @RequiresExtension(extension = Build.VERSION_CODES.S, version = UPDATE)
        private fun ofUpdate(
            at: ParcelFileDescriptor,
            password: String?,
        ): PdfSource {
            val renderer = PdfRendererPreV(at, LoadParams.Builder().apply { password?.let(::setPassword) }.build())
            return PdfSource(renderer, renderer.pageCount, reads = true) { index ->
                val page = renderer.openPage(index)
                object : PdfSheet, AutoCloseable by page {
                    override val size = Size(page.width.toFloat(), page.height.toFloat())

                    override fun render(
                        into: Bitmap,
                        with: Matrix,
                    ) = page.render(
                        into,
                        null,
                        with,
                        RenderParams.Builder(RenderParams.RENDER_MODE_FOR_DISPLAY).build(),
                    )

                    override fun words() = page.textContents.joinToString("") { it.text }

                    override fun letters() = letters(words(), size, page::selectContent)

                    override fun links() = links(page.gotoLinks, page.linkContents)
                }
            }
        }

        // Both are called only where one of the two above is.
        @SuppressLint("NewApi")
        private fun letters(
            text: String,
            size: Size,
            select: (SelectionBoundary, SelectionBoundary) -> PageSelection?,
        ) = PageLetters(text, size).also { page ->
            fun at(place: Int) =
                if (place in text.indices) select(SelectionBoundary(place), SelectionBoundary(place + 1)) else null

            val places = LetterPlaces(text) { at(it)?.selectedTextContents?.joinToString("") { part -> part.text } }
            for (index in text.indices) {
                if (text[index].isWhitespace()) continue
                val letter = at(places.of(index)) ?: continue
                val box =
                    letter.selectedTextContents
                        .firstOrNull()
                        ?.bounds
                        ?.firstOrNull() ?: continue
                val foot = letter.start.point ?: continue
                page.put(index, rect(box), Offset(foot.x.toFloat(), foot.y.toFloat()))
            }
        }

        @SuppressLint("NewApi")
        private fun links(
            inside: List<PdfPageGotoLinkContent>,
            out: List<PdfPageLinkContent>,
        ) = inside.map { PdfLink(it.bounds.map(::rect), it.destination.pageNumber, null) } +
            out.map { PdfLink(it.bounds.map(::rect), null, it.uri) }

        private fun rect(from: RectF) = Rect(from.left, from.top, from.right, from.bottom)
    }
}
