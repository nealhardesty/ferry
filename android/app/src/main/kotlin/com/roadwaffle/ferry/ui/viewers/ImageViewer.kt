package com.roadwaffle.ferry.ui.viewers

import android.animation.ValueAnimator
import android.graphics.ImageDecoder
import android.graphics.drawable.Animatable
import android.graphics.drawable.Drawable
import android.widget.ImageView
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.viewinterop.AndroidView
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import kotlin.math.abs

/** A picture, moving ones too. Two fingers or a double tap make it larger. */
@Composable
fun ImageViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val picture by produceState<Drawable?>(null, file.path) {
        try {
            val copy = file.fetch()
            value =
                withContext(Dispatchers.IO) {
                    ImageDecoder.decodeDrawable(ImageDecoder.createSource(copy)) { decoder, info, _ ->
                        // No phone shows more at once, and a large photo would not fit in memory.
                        val longest = maxOf(info.size.width, info.size.height)
                        decoder.setTargetSampleSize((longest / LONGEST).coerceAtLeast(1))
                    }
                }
        } catch (_: IOException) {
            file.onProblem(unreadable)
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            file.onProblem(error.problem())
        }
    }
    val drawable = picture ?: return Waiting(modifier)
    LaunchedEffect(drawable, file.slides) { file.slides?.seen = file.path }
    var scale by remember { mutableFloatStateOf(1f) }
    var at by remember { mutableStateOf(Offset.Zero) }
    var space by remember { mutableStateOf(IntSize.Zero) }

    val chrome = file.chrome
    val animated = drawable as? Animatable
    // It lies still for whoever has turned animations off, until they ask for it.
    LaunchedEffect(chrome, animated) {
        if (chrome != null) chrome.moves = animated?.let { ValueAnimator.areAnimatorsEnabled() }
    }
    DisposableEffect(chrome) { onDispose { chrome?.moves = null } }
    val moves = chrome?.moves ?: (file.slides != null && ValueAnimator.areAnimatorsEnabled())
    LaunchedEffect(animated, moves) { if (moves) animated?.start() else animated?.stop() }

    fun move(
        zoom: Float,
        by: Offset,
    ) {
        scale = (scale * zoom).coerceIn(1f, LARGEST)
        // The picture is never lost over the edge.
        val x = space.width * (scale - 1) / 2
        val y = space.height * (scale - 1) / 2
        at = Offset((at.x + by.x).coerceIn(-x, x), (at.y + by.y).coerceIn(-y, y))
    }

    /** Larger round a point, which stays where the finger is. */
    fun enlarge(point: Offset) {
        val middle = Offset(space.width / 2f, space.height / 2f)
        move(DOUBLE, (middle - point) * (DOUBLE - 1))
    }
    val moving = rememberTransformableState { _, zoom, pan, _ -> move(zoom, pan) }
    val name = lastName(file.path)
    Box(
        modifier
            .clipToBounds()
            .onSizeChanged { space = it }
            .pointerInput(Unit) {
                detectTapGestures(onDoubleTap = { if (scale > 1f) move(0f, Offset.Zero) else enlarge(it) })
            }.transformable(moving, canPan = { by ->
                // As it is, or at its edge, a finger that goes sideways goes on to the next file.
                val edge = space.width * (scale - 1) / 2
                val leaves = if (by.x > 0) at.x >= edge else at.x <= -edge
                scale > 1f && !(abs(by.x) > abs(by.y) && leaves)
            })
            .semantics { contentDescription = name },
    ) {
        AndroidView(
            factory = { ImageView(it) },
            modifier =
                Modifier.fillMaxSize().graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    translationX = at.x
                    translationY = at.y
                },
            onRelease = { (it.drawable as? Animatable)?.stop() },
        ) { view ->
            if (view.drawable !== drawable) {
                view.setImageDrawable(drawable)
            }
        }
    }
}

/** The file where it can be read by its path: fetched first when it is somewhere else. */
suspend fun Viewed.fetch(): File {
    if (archive != null) return File(ferry.core.openArchiveEntry(archive, path))
    return try {
        ferry.fetch(locationId, path) { fetching?.put(path, it) }
    } finally {
        fetching?.remove(path)
    }
}

private const val LONGEST = 4096
private const val LARGEST = 8f
private const val DOUBLE = 2.5f
