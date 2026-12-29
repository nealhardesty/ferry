package com.roadwaffle.ferry.ui.viewers

import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** The system's own renderer, which can hold only one page open at a time. */
private class Pages(
    file: File,
) {
    private val renderer = PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY))
    private val one = Mutex()
    private var closed = false
    val count = renderer.pageCount

    suspend fun draw(
        index: Int,
        width: Int,
    ): Bitmap? =
        withContext(Dispatchers.IO) {
            one.withLock {
                if (closed) return@withLock null
                renderer.openPage(index).use { page ->
                    val height = (width.toLong() * page.height / page.width.coerceAtLeast(1)).toInt()
                    createBitmap(width, height.coerceIn(1, width * TALLEST)).also {
                        it.eraseColor(android.graphics.Color.WHITE)
                        page.render(it, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                    }
                }
            }
        }

    suspend fun close() =
        withContext(Dispatchers.IO) {
            one.withLock {
                closed = true
                renderer.close()
            }
        }

    private companion object {
        const val TALLEST = 8
    }
}

@Composable
fun PdfViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val pages by produceState<Pages?>(null, file.path) {
        try {
            val copy = file.fetch()
            value = withContext(Dispatchers.IO) { Pages(copy) }
        } catch (_: IOException) {
            file.onProblem(unreadable)
        } catch (_: SecurityException) {
            // It asks for a password, which the system's renderer cannot give it.
            file.onProblem(unreadable)
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            file.onProblem(error.problem())
        }
    }
    val document = pages ?: return Waiting(modifier)
    DisposableEffect(document) {
        onDispose { file.ferry.launch { document.close() } }
    }
    BoxWithConstraints(modifier) {
        val width = with(LocalDensity.current) { maxWidth.roundToPx() }
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(document.count) { index ->
                val page by produceState<Bitmap?>(null, index, width) { value = document.draw(index, width) }
                val drawn = page
                if (drawn == null) {
                    Box(Modifier.fillMaxWidth().aspectRatio(A4).background(Color.White))
                } else {
                    Image(
                        drawn.asImageBitmap(),
                        stringResource(R.string.viewer_page, index + 1, document.count),
                        Modifier.fillMaxWidth(),
                    )
                }
            }
        }
    }
}

private const val A4 = 0.707f
