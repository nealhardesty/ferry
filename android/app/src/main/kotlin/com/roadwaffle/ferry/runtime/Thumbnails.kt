package com.roadwaffle.ferry.runtime

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.ImageDecoder
import android.graphics.pdf.PdfRenderer
import android.media.ThumbnailUtils
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.LruCache
import android.util.Size
import androidx.core.graphics.createBitmap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.ThumbnailImage
import uniffi.ferry_ffi.ThumbnailMaker
import uniffi.ferry_ffi.ThumbnailRef
import uniffi.ferry_ffi.ThumbnailRequest
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.roundToInt

/** What this device can draw a small picture of. An office document is not among them: Android has nothing for it. */
enum class Drawn(
    vararg extensions: String,
) {
    PICTURE("jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "bmp"),
    FILM("mp4", "m4v", "mov", "mkv", "webm", "3gp"),
    PDF("pdf"),
    ;

    private val extensions = extensions.toSet()

    companion object {
        fun of(path: String): Drawn? {
            val extension = path.substringAfterLast('/').substringAfterLast('.', "").lowercase()
            return entries.firstOrNull { extension in it.extensions }
        }
    }
}

/** A size no larger than [most] on its longest side, in the same shape. Nothing is made larger than it is. */
fun fitted(
    width: Int,
    height: Int,
    most: Int,
): Pair<Int, Int> {
    val by = most.toDouble() / maxOf(width, height, 1)
    if (by >= 1) return width to height
    return (width * by).roundToInt().coerceAtLeast(1) to (height * by).roundToInt().coerceAtLeast(1)
}

/** A size that just fills a square of [side], in the same shape. Nothing is made larger than it is. */
fun filling(
    width: Int,
    height: Int,
    side: Int,
): Pair<Int, Int> {
    val by = side.toDouble() / minOf(width, height).coerceAtLeast(1)
    if (by >= 1) return width to height
    return (width * by).roundToInt().coerceAtLeast(1) to (height * by).roundToInt().coerceAtLeast(1)
}

/** Draws what the core asks for (SPEC §9.6). The core decides when, and keeps what is made. */
class ThumbnailDrawing : ThumbnailMaker {
    override suspend fun make(request: ThumbnailRequest): ThumbnailImage? =
        withContext(Dispatchers.IO) {
            val drawn =
                try {
                    draw(request)
                } catch (error: Exception) {
                    // A file that is not what its name says has no picture. That is no failure.
                    if (error is CancellationException) throw error
                    null
                } catch (_: OutOfMemoryError) {
                    null
                } ?: return@withContext null
            val clear = drawn.hasAlpha()
            val out = ByteArrayOutputStream()
            drawn.compress(
                if (clear) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.JPEG,
                QUALITY,
                out,
            )
            drawn.recycle()
            ThumbnailImage(bytes = out.toByteArray(), file = null, extension = if (clear) "webp" else "jpg")
        }

    private fun draw(request: ThumbnailRequest): Bitmap? {
        val most = request.pixels.toInt()
        // What the core fetched is always a picture: a small one whole, or the preview inside a large one.
        request.sourceBytes?.let { return picture(ImageDecoder.createSource(ByteBuffer.wrap(it)), most) }
        val file = File(request.localPath ?: return null)
        return when (Drawn.of(request.path)) {
            Drawn.PICTURE -> picture(ImageDecoder.createSource(file), most)
            Drawn.FILM -> ThumbnailUtils.createVideoThumbnail(file, Size(most, most), null)
            Drawn.PDF -> page(file, most)
            null -> null
        }
    }

    private fun picture(
        source: ImageDecoder.Source,
        most: Int,
    ): Bitmap =
        ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            val (width, height) = fitted(info.size.width, info.size.height, most)
            decoder.setTargetSize(width, height)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }

    private fun page(
        file: File,
        most: Int,
    ): Bitmap? =
        ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use { open ->
            PdfRenderer(open).use { pdf ->
                if (pdf.pageCount == 0) return null
                pdf.openPage(0).use { first ->
                    // A page has no size in pixels: it is drawn as large as was asked for.
                    val by = most.toDouble() / maxOf(first.width, first.height, 1)
                    val width = (first.width * by).roundToInt().coerceAtLeast(1)
                    val height = (first.height * by).roundToInt().coerceAtLeast(1)
                    createBitmap(width, height).also {
                        it.eraseColor(Color.WHITE)
                        first.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                        it.setHasAlpha(false)
                    }
                }
            }
        }

    private companion object {
        const val QUALITY = 82
    }
}

/**
 * The small pictures of files, ready to be shown. A row asks while it is on the screen; when it goes, so does
 * its question, in the core too (SPEC §9.6).
 */
class Thumbnails(
    private val core: CoreInterface,
    private val events: Flow<Event>,
    private val scope: CoroutineScope,
) {
    /** What is ready to be shown. The files these were read from are the core's to keep. */
    private val ready =
        object : LruCache<String, Bitmap>(ROOM) {
            override fun sizeOf(
                key: String,
                value: Bitmap,
            ) = value.allocationByteCount
        }
    private val mutableForgotten = MutableStateFlow(0)

    /** Changes when everything was let go of: what is on the screen asks again. */
    val forgotten: StateFlow<Int> = mutableForgotten.asStateFlow()

    /** Which locations have pictures of their own, and when that was asked. */
    private val drawnThere = mutableMapOf<Long, Pair<Boolean, Long>>()

    fun begin() {
        core.setThumbnailMaker(ThumbnailDrawing())
        scope.launch {
            // Nothing of a vault stays in memory when it locks (SPEC §10.5).
            events.collect { if (it is Event.VaultLocked) forget() }
        }
    }

    fun forget() {
        mutableForgotten.update { it + 1 }
        ready.evictAll()
        synchronized(drawnThere) { drawnThere.clear() }
    }

    fun ready(
        item: BrowseItem,
        large: Boolean,
        side: Int,
    ): Bitmap? = ready[key(item, large, side)]

    /**
     * The picture of a file, to fill a square of [side] dots, or `null` when it has none. It may take as long as
     * the network does.
     */
    suspend fun of(
        item: BrowseItem,
        large: Boolean,
        side: Int,
    ): Bitmap? {
        ready(item, large, side)?.let { return it }
        if (!wants(item)) return null
        val now = forgotten.value
        val found =
            ask(item, large)
                // Of a large photo on a server only the small preview inside it is read.
                ?: (if (large) ask(item, large = false) else null)
                ?: return null
        val picture = withContext(Dispatchers.IO) { found.decoded(side) } ?: return null
        // A vault that locked in the meantime takes its pictures along.
        if (now != forgotten.value) return null
        ready.put(key(item, large, side), picture)
        return picture
    }

    private suspend fun ask(
        item: BrowseItem,
        large: Boolean,
    ): ThumbnailRef? =
        try {
            core.thumbnail(item.locationId, item.path, large, item.size, item.modifiedMs, item.version, ON_SCREEN)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            // It could not be reached just now. The row asks again when it is next on the screen.
            null
        }

    /**
     * Which files are asked about: what can be drawn here, and every file where the store draws its own. Never a
     * folder, never a damaged file, and never what is not here and is only shown in its place.
     */
    private suspend fun wants(item: BrowseItem): Boolean {
        if (item.kind == ItemKind.FOLDER || item.isDamaged || item.source != null) return false
        if (Drawn.of(item.path) != null) return true
        val now = SystemClock.elapsedRealtime()
        // "No" is also the answer of a server that was away, so it is asked again after a while.
        synchronized(drawnThere) { drawnThere[item.locationId] }
            ?.let { (has, asked) -> if (has || now - asked < ASK_AGAIN_MS) return has }
        val has =
            try {
                core.storeHasThumbnails(item.locationId)
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                false
            }
        synchronized(drawnThere) { drawnThere[item.locationId] = has to now }
        return has
    }

    /** No larger than it is shown: a screen full of large ones would not stay in memory. */
    private fun ThumbnailRef.decoded(side: Int): Bitmap? {
        val source =
            bytes?.let { ImageDecoder.createSource(ByteBuffer.wrap(it)) }
                ?: path?.let { ImageDecoder.createSource(File(it)) }
                ?: return null
        return runCatching {
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                val (width, height) = filling(info.size.width, info.size.height, side)
                decoder.setTargetSize(width, height)
            }
        }.getOrNull()
    }

    companion object {
        private const val ROOM = 48 * 1024 * 1024
        private const val ON_SCREEN = 10
        private const val ASK_AGAIN_MS = 60_000L

        /** A file that changed is another picture. */
        fun key(
            item: BrowseItem,
            large: Boolean,
            side: Int,
        ) = "${item.locationId}|${item.path}|${item.size}|${item.modifiedMs}|${item.version}|$large|$side"
    }
}
