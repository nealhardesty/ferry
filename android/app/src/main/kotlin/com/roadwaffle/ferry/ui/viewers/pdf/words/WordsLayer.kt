package com.roadwaffle.ferry.ui.viewers.pdf.words

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.PersistableBundle
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.viewers.pdf.isSpokenTo
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What may be done with the words of a page, by whoever shows it. */
internal class WordsUse(
    val words: PdfWords,
    val speech: PdfSpeech,
    /** What is copied out of a vault is not shown again by the system, nor sent to other devices. */
    val isPrivate: Boolean,
    /** Whether the pages that are on screen are these. */
    val isOnScreen: (Int) -> Boolean,
    /** A place that does something else when it is held: a link inside the document. */
    val isTaken: suspend (page: Int, at: Offset) -> Boolean,
    val onFind: (String) -> Unit,
) {
    /** By the keys; the floating bar has a button of its own. */
    fun copySelected(context: Context) {
        words.selected?.let { context.copy(it.words, isPrivate) }
        words.clearSelection()
    }
}

/**
 * Lies over one page and holds what is to be seen of its words: the sentence that is read aloud, and what a person
 * selects with a long press and two handles. [part] is the part of the page that is shown, in its points.
 */
@Composable
internal fun WordsLayer(
    use: WordsUse,
    page: Int,
    part: Rect,
    modifier: Modifier = Modifier,
) {
    val words = use.words
    val selected = words.selected?.takeIf { it.page == page }
    val spoken = use.speech.sentence?.takeIf { it.page == page && use.speech.state != PdfSpeech.State.OFF }
    val marks by produceState(emptyList<Rect>(), spoken) {
        val text = spoken?.let { words.of(page) }
        value =
            text
                ?.blocks
                ?.getOrNull(spoken.block)
                ?.onPage(spoken.range)
                ?.flatMap(text::marks)
                .orEmpty()
    }
    val chosen = remember(selected) { selected?.let { it.text.marks(it.range) }.orEmpty() }
    val color = MaterialTheme.colorScheme.primary
    val haptics = LocalHapticFeedback.current
    val now by rememberUpdatedState(use)
    var place by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var moves by remember { mutableStateOf(false) }
    val toolbar = rememberToolbar(use, selected, moves) { place?.on(chosen, part) }
    // Two taps follow each other faster than the words of a full page are read. Not for pages that only fly past.
    LaunchedEffect(page) {
        delay(RESTS_MS)
        words.makeReady(page)
    }
    LaunchedEffect(selected != null, use.isOnScreen(page)) {
        if (selected != null &&
            !use.isOnScreen(page)
        ) {
            words.clearSelection()
        }
    }
    DisposableEffect(page) { onDispose { if (words.selected?.page == page) words.clearSelection() } }
    BackHandler(selected != null) { words.clearSelection() }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val said by produceState("", page) {
        // To a screen reader the page is its words, not a picture with a number.
        if (context.isSpokenTo()) {
            value =
                words
                    .of(page)
                    ?.blocks
                    .orEmpty()
                    .joinToString("\n") { it.text }
        }
    }
    Box(
        modifier
            .onGloballyPositioned {
                place = it
                toolbar.moved()
            }.testTag(if (selected == null) "pdf-words" else "pdf-words-selected")
            .then(if (said.isEmpty()) Modifier else Modifier.semantics { contentDescription = said })
            .pointerInput(page, part) {
                fun onPage(at: Offset) =
                    Offset(part.left + at.x / size.width * part.width, part.top + at.y / size.height * part.height)
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    words.makeReady(page)
                    var isTaken = false
                    scope.launch { isTaken = now.isTaken(page, onPage(down.position)) }
                    val before = words.selected?.takeIf { it.page == page }
                    val grip = before?.let { gripAt(it, down.position, part, size, GRIP.toPx()) }
                    if (grip != null) {
                        down.consume()
                        moves = true
                        drag(down) { at -> words.stretch(before, grip, onPage(at - grip.off)) }
                        moves = false
                        return@awaitEachGesture
                    }
                    var up: PointerInputChange? = null
                    val isHeld =
                        try {
                            withTimeout(viewConfiguration.longPressTimeoutMillis) { up = waitForUpOrCancellation() }
                            false
                        } catch (_: PointerEventTimeoutCancellationException) {
                            true
                        }
                    if (!isHeld) {
                        // A tap beside what is selected lets go of it, and does nothing else.
                        if (words.selected != null) {
                            up?.let {
                                it.consume()
                                words.clearSelection()
                            }
                        }
                        return@awaitEachGesture
                    }
                    val at = onPage(down.position)
                    if (isTaken || !words.selectWord(page, at)) return@awaitEachGesture
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    val word = words.selected ?: return@awaitEachGesture
                    moves = true
                    // The finger need not be lifted to select more.
                    drag(down) { words.stretch(word, null, onPage(it)) }
                    moves = false
                }
            }.drawBehind {
                fun here(box: Rect) = box.on(part, size)
                for (mark in marks) {
                    val box = here(mark)
                    drawRoundRect(SPOKEN, box.topLeft, box.size, CornerRadius(3.dp.toPx()))
                }
                for (mark in chosen) {
                    val box = here(mark)
                    drawRect(color.copy(alpha = 0.35f), box.topLeft, box.size)
                }
                if (selected != null) grips(selected, part, color)
            },
    )
}

/** The color of the sentence that is read aloud, on paper and on black. */
internal val SPOKEN = Color(0x59FF9500)
private const val RESTS_MS = 250L
private val GRIP = 11.dp

private fun Rect.on(
    part: Rect,
    size: Size,
): Rect {
    val (wide, high) = size.width / part.width to size.height / part.height
    return Rect(
        (left - part.left) * wide,
        (top - part.top) * high,
        (right - part.left) * wide,
        (bottom - part.top) * high,
    )
}

private fun Offset.on(
    part: Rect,
    size: Size,
) = Offset((x - part.left) / part.width * size.width, (y - part.top) / part.height * size.height)

/** One of the two handles, and how far from its line's end the finger took it. */
private class Grip(
    val isStart: Boolean,
    val off: Offset,
)

private fun gripAt(
    selected: Selected,
    at: Offset,
    part: Rect,
    size: IntSize,
    radius: Float,
): Grip? {
    val (start, end) = selected.text.ends(selected.range) ?: return null
    val whole = Size(size.width.toFloat(), size.height.toFloat())

    fun of(
        corner: Offset,
        isStart: Boolean,
    ): Pair<Grip, Float> {
        val tip = corner.on(part, whole)
        val middle = tip + Offset(if (isStart) -radius else radius, radius)
        // What is dragged is the middle of the line, and the finger is under it.
        return Grip(isStart, at - tip + Offset(0f, radius)) to (at - middle).getDistance()
    }
    return listOf(of(start, true), of(end, false)).minBy { it.second }.takeIf { it.second < radius * 2.2f }?.first
}

/** As the system draws its own: a drop whose tip is at the letter. */
private fun DrawScope.grips(
    selected: Selected,
    part: Rect,
    color: Color,
) {
    val (start, end) = selected.text.ends(selected.range) ?: return
    val radius = GRIP.toPx()
    for ((corner, side) in listOf(start to -1f, end to 1f)) {
        val tip = corner.on(part, size)
        val middle = tip + Offset(side * radius, radius)
        drawCircle(color, radius, middle)
        drawRect(color, Offset(minOf(tip.x, middle.x), tip.y), Size(radius, radius))
    }
}

/** What is selected from where it began to the finger: by words with the first press, by letters with a handle. */
private fun PdfWords.stretch(
    from: Selected,
    grip: Grip?,
    to: Offset,
) {
    val place = from.text.placeAt(to) ?: return
    val first = from.range.first
    val last = from.range.last
    val range =
        when {
            grip == null -> {
                val word = from.text.wordAt(to)
                minOf(first, word?.first ?: place)..maxOf(last, word?.last ?: (place - 1))
            }

            grip.isStart -> {
                if (place <= last) place..last else last + 1 until place
            }

            else -> {
                if (place > first) first until place else place until first
            }
        }
    if (!range.isEmpty() && range != selected?.range) select(from.page, range)
}

private suspend fun AwaitPointerEventScope.drag(
    down: PointerInputChange,
    onMove: (Offset) -> Unit,
) {
    while (true) {
        val change = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: return
        val isOver = !change.pressed
        if (change.position != change.previousPosition && !isOver) onMove(change.position)
        change.consume()
        if (isOver) return
    }
}

/** Where the boxes are in the window's view. */
private fun LayoutCoordinates.on(
    boxes: List<Rect>,
    part: Rect,
): Rect? {
    if (!isAttached || boxes.isEmpty()) return null
    val whole = boxes.reduce(Rect::with).on(part, Size(size.width.toFloat(), size.height.toFloat()))
    return Rect(localToRoot(whole.topLeft), localToRoot(whole.bottomRight))
}

/** The system's own floating bar over what is selected. */
private class Toolbar(
    private val view: View,
) {
    private var mode: ActionMode? = null
    var use: WordsUse? = null
    var selected: Selected? = null
    var box: () -> Rect? = { null }

    fun show() {
        if (mode ==
            null
        ) {
            mode = view.startActionMode(Bar(), ActionMode.TYPE_FLOATING)
        } else {
            mode?.invalidateContentRect()
        }
    }

    fun moved() {
        mode?.invalidateContentRect()
    }

    /** It goes; what is selected stays. */
    fun hide() {
        val before = mode
        mode = null
        before?.finish()
    }

    private inner class Bar : ActionMode.Callback2() {
        private val others =
            view.context.packageManager
                .queryIntentActivities(Intent(Intent.ACTION_PROCESS_TEXT).setType(PLAIN), 0)
                .filter { it.activityInfo.exported }

        override fun onCreateActionMode(
            mode: ActionMode,
            menu: Menu,
        ): Boolean {
            fun add(
                id: Int,
                words: CharSequence,
            ) = menu.add(Menu.NONE, id, id, words).setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
            add(COPY, view.context.getString(android.R.string.copy))
            add(SHARE, view.context.getString(R.string.share))
            add(FIND, view.context.getString(R.string.pdf_find))
            add(SPEAK, view.context.getString(R.string.speech_from_here))
            // Translate, and whatever else other apps do with words.
            others.forEachIndexed { index, app -> add(OTHERS + index, app.loadLabel(view.context.packageManager)) }
            return true
        }

        override fun onPrepareActionMode(
            mode: ActionMode,
            menu: Menu,
        ) = false

        override fun onActionItemClicked(
            mode: ActionMode,
            item: MenuItem,
        ): Boolean {
            val use = use ?: return true
            val chosen = selected ?: return true
            val context = view.context
            val said = chosen.words
            when (item.itemId) {
                COPY -> {
                    context.copy(said, use.isPrivate)
                }

                SHARE -> {
                    context.begin(
                        Intent.createChooser(
                            Intent(Intent.ACTION_SEND).setType(PLAIN).putExtra(Intent.EXTRA_TEXT, said),
                            null,
                        ),
                    )
                }

                FIND -> {
                    use.onFind(said.replace(Regex("\\s+"), " "))
                }

                SPEAK -> {
                    use.speech.start(chosen.page, chosen.range.first)
                }

                else -> {
                    val app = others.getOrNull(item.itemId - OTHERS)?.activityInfo ?: return true
                    context.begin(
                        Intent(Intent.ACTION_PROCESS_TEXT)
                            .setType(PLAIN)
                            .setClassName(app.packageName, app.name)
                            .putExtra(Intent.EXTRA_PROCESS_TEXT, said)
                            .putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true),
                    )
                }
            }
            use.words.clearSelection()
            return true
        }

        override fun onDestroyActionMode(ended: ActionMode) {
            // Ended by the system and not by Ferry: nothing may stay selected without its bar.
            if (mode === ended) {
                mode = null
                use?.words?.clearSelection()
            }
        }

        override fun onGetContentRect(
            mode: ActionMode,
            view: View,
            out: android.graphics.Rect,
        ) {
            val box = box() ?: return super.onGetContentRect(mode, view, out)
            // The handles hang under the last line.
            val grips = (GRIP.value * 2 * view.resources.displayMetrics.density).toInt()
            out.set(box.left.toInt(), box.top.toInt(), box.right.toInt(), box.bottom.toInt() + grips)
            if (!out.intersect(0, 0, view.width, view.height)) out.set(0, 0, view.width, 1)
        }
    }

    private companion object {
        const val PLAIN = "text/plain"
        const val COPY = 1
        const val SHARE = 2
        const val FIND = 3
        const val SPEAK = 4
        const val OTHERS = 10
    }
}

@Composable
private fun rememberToolbar(
    use: WordsUse,
    selected: Selected?,
    moves: Boolean,
    box: () -> Rect?,
): Toolbar {
    val view = LocalView.current
    val toolbar = remember(view) { Toolbar(view) }
    toolbar.use = use
    toolbar.selected = selected
    toolbar.box = box
    LaunchedEffect(selected, moves) { if (selected == null || moves) toolbar.hide() else toolbar.show() }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }
    return toolbar
}

private fun Context.begin(intent: Intent) {
    try {
        startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        // The app was removed since the bar came up.
    } catch (_: SecurityException) {
        // It lists itself and lets nobody in.
    }
}

/** From a vault the words are marked as secret: no preview, and no copy on the person's other devices. */
internal fun Context.copy(
    words: String,
    isPrivate: Boolean,
) {
    val clip = ClipData.newPlainText("", words)
    if (isPrivate) clip.markPrivate()
    getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
}

internal fun ClipData.markPrivate() {
    description.extras = PersistableBundle().apply { putBoolean(IS_SENSITIVE, true) }
}

/** `ClipDescription.EXTRA_IS_SENSITIVE`, by its value: Android has the name since 13, and 12 passes over it. */
private const val IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
