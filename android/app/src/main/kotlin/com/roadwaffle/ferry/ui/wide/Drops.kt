package com.roadwaffle.ferry.ui.wide

import android.content.ClipData
import android.content.ClipDescription
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Point
import android.net.Uri
import android.view.DragAndDropPermissions
import android.view.DragEvent
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.runtime.CarriedFiles
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.runtime.Shared
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What a finger carries, and what is written beside it. */
class Carrying(
    val what: Selection,
    val words: String,
    /** Those of it that are files, which another app can be given. */
    val files: List<String> = emptyList(),
)

/** A list that takes what is dropped on it: a folder, or the sidebar. */
class DropSpot(
    /** The pane it is in; `null` for the sidebar. */
    val area: Area?,
    val list: ScrollableState,
    /** Where things go that are dropped beside every row; `null` where nothing does. */
    val base: () -> Place.Folder?,
    /** The folder a row stands for, by the key it has in the list. */
    val row: (Any) -> Place.Folder?,
    /** Opens a folder that things are held over. */
    val open: ((Place.Folder) -> Unit)? = null,
) {
    var at: LayoutCoordinates? = null

    fun bounds(): Rect = at?.takeIf { it.isAttached }?.boundsInRoot() ?: Rect.Zero

    fun under(point: Offset): Place.Folder? {
        val x = point.x - bounds().left
        val y = point.y - bounds().top
        val key =
            when (list) {
                is LazyListState -> {
                    val at = y + list.layoutInfo.viewportStartOffset
                    list.layoutInfo.visibleItemsInfo
                        .firstOrNull { at >= it.offset && at < it.offset + it.size }
                        ?.key
                }

                is LazyGridState -> {
                    val at = y + list.layoutInfo.viewportStartOffset
                    list.layoutInfo.visibleItemsInfo
                        .firstOrNull {
                            at >= it.offset.y && at < it.offset.y + it.size.height &&
                                x >= it.offset.x && x < it.offset.x + it.size.width
                        }?.key
                }

                else -> {
                    null
                }
            }
        return key?.let(row)
    }
}

/**
 * Everything that can be dropped on, asked by where the finger is. Rows that come while something is carried
 * (a list that scrolls, a folder that opens) take it like the rest, which a target of their own would not.
 */
@Stable
class Drops(
    private val shell: Shell,
) {
    private val spots = mutableStateListOf<DropSpot>()
    var carrying by mutableStateOf<Carrying?>(null)
        internal set
    internal var dragging by mutableStateOf(false)
    internal var point by mutableStateOf<Offset?>(null)

    /** What would take it now, and whether that is a row and not the whole list. */
    var over by mutableStateOf<Pair<Area?, Place.Folder>?>(null)
        internal set
    var overRow by mutableStateOf(false)
        internal set

    internal fun add(spot: DropSpot) = spots.add(spot)

    internal fun remove(spot: DropSpot) = spots.remove(spot)

    /** The sidebar first, which can lie over a pane. A pane that waits behind the other takes nothing. */
    internal fun spot(point: Offset): DropSpot? {
        if (Key.held) return null
        return spots
            .filter { it.area == null || shell.arrangement != Arrangement.ONE || it.area == shell.active }
            .sortedBy { it.area != null }
            .let { all ->
                all.lastOrNull { it.area == null && point in it.bounds() }
                    ?: all.lastOrNull { point in it.bounds() }
            }
    }

    internal fun look() {
        val now = point
        val spot = now?.let(::spot)
        val row = now?.let { spot?.under(it) }?.takeIf(::takes)
        val to = row ?: spot?.base?.invoke()?.takeIf(::takes)
        overRow = row != null
        over = to?.let { spot?.area to it }
    }

    /** Files of another app are taken by every folder. */
    private fun takes(folder: Place.Folder) = carrying?.let { DropPlan.of(it.what, folder) != null } ?: true

    internal fun end() {
        dragging = false
        carrying = null
        point = null
        over = null
        overRow = false
    }
}

val LocalDrops = staticCompositionLocalOf<Drops> { error("Nothing is dropped here") }

/** Lets a list take what is dropped. Goes on the list itself. */
@Composable
fun Modifier.takesDrops(spot: DropSpot): Modifier {
    val drops = LocalDrops.current
    DisposableEffect(drops, spot) {
        drops.add(spot)
        onDispose { drops.remove(spot) }
    }
    return onGloballyPositioned { spot.at = it }
}

/** The whole window takes drops, and finds the list and the row under the finger. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun Modifier.dropsLand(
    ferry: Ferry,
    drops: Drops,
): Modifier {
    val activity = LocalActivity.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val edge = with(LocalDensity.current) { EDGE.toPx() }
    var failed by remember { mutableStateOf<Problem?>(null) }
    ProblemDialog(failed, { failed = null })

    fun land(
        event: DragEvent,
        onto: Place.Folder,
    ): Boolean {
        val own = event.localState as? Carrying
        if (own != null) {
            val plan = DropPlan.of(own.what, onto) ?: return false
            try {
                ferry.transfers.carry(plan, onto)
            } catch (error: Exception) {
                failed = error.problem()
            }
            return true
        }
        val given = filesOf(event.clipData)
        if (given.isEmpty()) return false
        // The leave to read them ends with the drop unless it is asked for, and is given back when they are here.
        val leave: DragAndDropPermissions? = activity?.requestDragAndDropPermissions(event)
        scope.launch {
            try {
                ferry.transfers.bringIn(
                    Inbox.take(context, given.map { Shared.Stream(it) }),
                    onto.locationId,
                    onto.path,
                )
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                failed = error.problem()
            } finally {
                leave?.release()
            }
        }
        return true
    }
    val target =
        remember(drops) {
            object : DragAndDropTarget {
                override fun onStarted(event: DragAndDropEvent) {
                    drops.carrying = event.toAndroidDragEvent().localState as? Carrying
                    drops.dragging = true
                }

                override fun onMoved(event: DragAndDropEvent) {
                    drops.point = event.toAndroidDragEvent().let { Offset(it.x, it.y) }
                    drops.look()
                }

                override fun onExited(event: DragAndDropEvent) {
                    drops.point = null
                    drops.look()
                }

                override fun onDrop(event: DragAndDropEvent): Boolean {
                    onMoved(event)
                    val onto = drops.over ?: return false
                    return land(event.toAndroidDragEvent(), onto.second)
                }

                override fun onEnded(event: DragAndDropEvent) = drops.end()
            }
        }
    LaunchedEffect(drops.dragging) {
        var held: Place.Folder? = null
        var since = 0L
        val rest = EdgeRest()
        while (drops.dragging) {
            delay(FRAME_MS)
            val point = drops.point ?: continue
            val spot = drops.spot(point) ?: continue
            val bounds = spot.bounds()
            // Near its top or foot a list goes on by itself.
            val by =
                when {
                    point.y < bounds.top + edge -> -(bounds.top + edge - point.y)
                    point.y > bounds.bottom - edge -> point.y - (bounds.bottom - edge)
                    else -> 0f
                }
            if (rest.goesOn(by, point.y) && spot.list.scrollBy(by / SLOWNESS) != 0f) {
                drops.look()
                held = null
                continue
            }
            // Held over a folder, it opens, so that things can be carried deeper.
            val row = if (drops.overRow) drops.over?.second else null
            if (row != held) {
                held = row
                since = 0
            }
            since += FRAME_MS
            if (row != null && since >= HOLD_MS && spot.open != null) {
                held = null
                since = 0
                spot.open.invoke(row)
                delay(HOLD_MS / 2)
                drops.look()
            }
        }
    }
    return dragAndDropTarget(
        shouldStartDragAndDrop = {
            val event = it.toAndroidDragEvent()
            event.localState is Carrying || event.clipDescription?.let(::bringsFiles) == true
        },
        target = target,
    )
}

private fun bringsFiles(what: ClipDescription): Boolean =
    (0 until what.mimeTypeCount).any {
        !what.getMimeType(it).startsWith("text/") ||
            what.getMimeType(it) == "text/uri-list"
    }

private fun filesOf(clip: ClipData?): List<Uri> =
    clip
        ?.let { all ->
            (0 until all.itemCount).mapNotNull { all.getItemAt(it).uri }
        }?.filter { it.scheme == "content" }
        .orEmpty()

/**
 * Whether a list goes on by itself: while something is held at its edge or carried towards it. What only comes in
 * across the edge, from the other pane, is on its way to a row, and that row stays where it is.
 */
internal class EdgeRest {
    private var last = Float.NaN
    private var rested = 0L

    /** Asked once a frame. [by] is how far to scroll, below zero at the top; [y] is where the finger is. */
    fun goesOn(
        by: Float,
        y: Float,
    ): Boolean {
        val leaves = if (by > 0) y < last else y > last
        rested = if (by == 0f || leaves) 0 else rested + FRAME_MS
        last = y
        return rested > REST_MS
    }

    private companion object {
        const val REST_MS = 150L
    }
}

private val EDGE = 56.dp
private const val SLOWNESS = 6f
private const val FRAME_MS = 16L
private const val HOLD_MS = 900L

/**
 * Lets a row be carried: held and then moved, or simply moved with a mouse. Held and let go it does what it
 * did before, which is to open the row's menu.
 */
@Composable
fun Modifier.carried(
    enabled: Boolean,
    onStart: () -> Carrying?,
): Modifier {
    if (!enabled) return this
    val view = LocalView.current
    val begin by rememberUpdatedState(onStart)
    return pointerInput(view) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val slop = viewConfiguration.touchSlop
            var held = down.type == PointerType.Mouse
            val since = down.uptimeMillis
            while (true) {
                val left = viewConfiguration.longPressTimeoutMillis - (System.nanoTime() / NANOS - since)
                val event =
                    if (held) {
                        awaitPointerEvent(PointerEventPass.Initial)
                    } else {
                        withTimeoutOrNull(left.coerceAtLeast(1)) { awaitPointerEvent(PointerEventPass.Initial) }
                    }
                if (event == null) {
                    held = true
                    continue
                }
                val now = event.changes.firstOrNull { it.id == down.id }
                if (now == null || !now.pressed || event.changes.size > 1) break
                val moved = (now.position - down.position).getDistance()
                if (moved <= slop) continue
                // Moved before it was held: the list is scrolled.
                if (!held) break
                begin()?.let { view.carry(it) }
                break
            }
        }
    }
}

private const val NANOS = 1_000_000L

private fun View.carry(what: Carrying) {
    // Another app is given the files. A folder stays within Ferry.
    val files = CarriedFiles.offer(context.packageName, Selection(what.what.locationId, what.files))
    if (files.isEmpty()) {
        startDragAndDrop(ClipData.newPlainText(what.words, what.words), Label(this, what.words), what, 0)
        return
    }
    val types = what.files.map(CarriedFiles::typeOf).distinct()
    val clip = ClipData(what.words, types.toTypedArray(), ClipData.Item(files.first()))
    for (file in files.drop(1)) clip.addItem(ClipData.Item(file))
    startDragAndDrop(clip, Label(this, what.words), what, View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ)
}

/** The words under the finger: a name, or how many. */
private class Label(
    view: View,
    private val words: String,
) : View.DragShadowBuilder(view) {
    private val scale = view.resources.displayMetrics.density
    private val text =
        Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = android.graphics.Color.WHITE
            textSize = 15 * view.resources.displayMetrics.density * view.resources.configuration.fontScale
        }
    private val ground = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = GROUND }
    private val shown = if (words.length > LONGEST) words.take(LONGEST) + "…" else words
    private val width = (text.measureText(shown) + 32 * scale).toInt()
    private val height = (text.fontSpacing + 20 * scale).toInt()

    override fun onProvideShadowMetrics(
        size: Point,
        touch: Point,
    ) {
        size.set(width, height)
        // Above the finger, where it can be read.
        touch.set(width / 2, height + (12 * scale).toInt())
    }

    override fun onDrawShadow(canvas: Canvas) {
        val round = height / 2f
        canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), round, round, ground)
        canvas.drawText(shown, 16 * scale, height / 2f - (text.ascent() + text.descent()) / 2, text)
    }

    private companion object {
        const val LONGEST = 32
        const val GROUND = 0xE60B3954.toInt()
    }
}
