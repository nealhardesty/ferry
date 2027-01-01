package com.roadwaffle.ferry.ui.viewers.pdf

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import com.roadwaffle.ferry.ui.viewers.ViewerChrome
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** A place on a page, in the page's points from its top left. */
internal class Spot(
    val page: Int,
    val x: Float,
    val y: Float,
)

/** What a finger on the pages does (SPEC §22.10). This is the one place where that is decided. */
internal class PdfTouches(
    private val reader: PdfReader,
    private val chrome: ViewerChrome?,
    private val context: Context,
    /** A finger held on a page, and not on a link: on words, or on nothing. */
    private val onHeld: (Spot) -> Unit = {},
) {
    /** A link first, then an edge that turns the page; else the bars go or come. [x] and [width] are the pane's, in dp. */
    suspend fun tap(
        spot: Spot?,
        x: Float,
        width: Float,
    ) {
        if (reader.peek != null) {
            reader.peek = null
            return
        }
        val link = spot?.let { reader.linkAt(it.page, it.x, it.y) }
        when {
            link?.page != null -> {
                reader.go(link.page, leap = true)
            }

            link?.uri != null -> {
                context.follow(link.uri)
            }

            reader.turnAtEdge(x, width) -> {}

            chrome != null && !reader.finding && !context.isSpokenTo() -> {
                chrome.hidden = !chrome.hidden
            }
        }
    }

    /** A link inside the document shows where it leads. Returns whether anything came of it. */
    suspend fun hold(spot: Spot): Boolean {
        val link = reader.linkAt(spot.page, spot.x, spot.y)
        if (link == null) {
            onHeld(spot)
            return false
        }
        reader.peek = PdfPeek(link.page ?: return false)
        return true
    }
}

/** Hears taps on the pages, and a finger that is held: for all of the pane, also beside a page that is narrower. */
@Composable
internal fun Modifier.touches(
    touches: PdfTouches,
    spotAt: (Offset) -> Spot?,
    onDouble: (Offset) -> Unit,
): Modifier {
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    // The block that waits for fingers outlives a drawing, and must not go by where the page stood in an earlier one.
    val spot by rememberUpdatedState(spotAt)
    val doubled by rememberUpdatedState(onDouble)
    return pointerInput(touches) {
        coroutineScope {
            // A tap is one for as long as the finger is on the page, however far it goes there. A push up or
            // down where nothing scrolls is none, and must not hide the bars.
            var strays = false
            // At once: this block begins with the first touch, which a moment later would have been missed.
            launch(start = CoroutineStart.UNDISPATCHED) {
                awaitEachGesture {
                    val from = awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial).position
                    val slop = viewConfiguration.touchSlop
                    strays = false
                    do {
                        val now = awaitPointerEvent(PointerEventPass.Initial).changes
                        strays = strays || now.size > 1 || now.any { (it.position - from).getDistance() > slop }
                    } while (now.any { it.pressed })
                }
            }
            detectTapGestures(
                onDoubleTap = { if (!strays) doubled(it) },
                onLongPress = { at ->
                    val held = spot(at)
                    if (!strays && held != null) {
                        scope.launch {
                            if (touches.hold(held)) haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        }
                    }
                },
                onTap = { at ->
                    val tapped = spot(at)
                    if (!strays) {
                        scope.launch { touches.tap(tapped, at.x.toDp().value, size.width.toDp().value) }
                    }
                },
            )
        }
    }
}

/** A link out of a document opens in the browser: these kinds, and nothing else. */
internal fun Context.follow(uri: Uri) {
    if (uri.scheme?.lowercase() !in setOf("http", "https", "mailto")) return
    runCatching { startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

/** With a screen reader a bar that is hidden could not be found again. */
internal fun Context.isSpokenTo() =
    getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true
