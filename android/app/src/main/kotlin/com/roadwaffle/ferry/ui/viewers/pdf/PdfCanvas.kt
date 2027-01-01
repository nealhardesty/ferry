package com.roadwaffle.ferry.ui.viewers.pdf

import android.graphics.Bitmap
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.viewers.pdf.words.WordsLayer
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

internal const val LARGEST = 8f
private const val DOUBLE = 2.5f

/** What is left beside a column that fills the width, in points. */
private const val COLUMN_RIM = 8f
private const val REST_MS = 150L

/** One page of the document, as large as it is laid out. */
@Composable
private fun PageView(
    reader: PdfReader,
    index: Int,
    /** Its size when nothing is made larger: what is drawn once and kept while two fingers work. */
    fit: IntSize,
    modifier: Modifier,
    onTap: (PdfLink?) -> Unit,
    onDouble: (Offset) -> Unit,
) {
    val source = reader.source ?: return
    val part = reader.shown(index)
    val whole by produceState<Bitmap?>(null, source, index, fit, part) {
        value = source.draw(index, part, fit.width, fit.height)
    }
    // What is in sight of it, as shares of its size, and how large all of it is.
    var seen by remember { mutableStateOf(Rect.Zero) }
    var laid by remember { mutableStateOf(IntSize.Zero) }
    val sharp by produceState<Pair<Rect, Bitmap>?>(null, source, index, part, seen, laid) {
        value = null
        if (laid.width <= fit.width * SHARPER || seen.isEmpty) return@produceState
        delay(REST_MS)
        val at =
            Rect(
                part.left + seen.left * part.width,
                part.top + seen.top * part.height,
                part.left + seen.right * part.width,
                part.top + seen.bottom * part.height,
            )
        source
            .draw(index, at, (seen.width * laid.width).roundToInt(), (seen.height * laid.height).roundToInt())
            ?.let { value = seen to it }
    }
    val scope = rememberCoroutineScope()
    // The block that waits for fingers outlives a drawing, and must not go by where the page stood in an earlier one.
    val tapped by rememberUpdatedState(onTap)
    val doubled by rememberUpdatedState(onDouble)
    val words = stringResource(R.string.pdf_page, index + 1)
    val ready = whole != null
    Box(
        modifier
            .onGloballyPositioned {
                val at = it.positionInWindow()
                val sight = it.boundsInWindow().translate(-at.x, -at.y)
                laid = it.size
                seen =
                    if (it.size.width == 0 || it.size.height == 0) {
                        Rect.Zero
                    } else {
                        Rect(
                            sight.left / it.size.width,
                            sight.top / it.size.height,
                            sight.right / it.size.width,
                            sight.bottom / it.size.height,
                        )
                    }
            }.testTag(if (ready) "pdf-page-${index + 1}" else "pdf-waits")
            .semantics { contentDescription = words }
            .pointerInput(reader, part) {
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
                                strays = strays || now.any { (it.position - from).getDistance() > slop }
                            } while (now.any { it.pressed })
                        }
                    }
                    detectTapGestures(
                        onDoubleTap = { if (!strays) doubled(it) },
                        onTap = { at ->
                            if (strays) return@detectTapGestures
                            val x = part.left + at.x / size.width * part.width
                            val y = part.top + at.y / size.height * part.height
                            scope.launch { tapped(reader.linkAt(index, x, y)) }
                        },
                    )
                }
            }.drawBehind {
                drawRect(if (reader.dark) Color.Black else Color.White)
                val filter = if (reader.dark) OPPOSITE else null
                val all = IntSize(size.width.roundToInt(), size.height.roundToInt())
                whole?.let {
                    drawImage(
                        it.asImageBitmap(),
                        dstSize = all,
                        colorFilter = filter,
                        filterQuality = FilterQuality.Medium,
                    )
                }
                sharp?.let { (at, picture) ->
                    drawImage(
                        picture.asImageBitmap(),
                        dstOffset = IntOffset((at.left * size.width).roundToInt(), (at.top * size.height).roundToInt()),
                        dstSize = IntSize((at.width * size.width).roundToInt(), (at.height * size.height).roundToInt()),
                        colorFilter = filter,
                    )
                }
                val chosen = reader.hits.getOrNull(reader.hit)
                for (hit in reader.hits) {
                    if (hit.page != index) continue
                    for (box in hit.at) {
                        drawRect(
                            if (hit === chosen) CHOSEN else FOUND,
                            Offset(
                                (box.left - part.left) / part.width * size.width,
                                (box.top - part.top) / part.height * size.height,
                            ),
                            androidx.compose.ui.geometry.Size(
                                box.width / part.width * size.width,
                                box.height / part.height * size.height,
                            ),
                        )
                    }
                }
            },
    ) { WordsLayer(reader.use, index, part, Modifier.matchParentSize()) }
}

private const val SHARPER = 1.05f
private val FOUND = Color(0x66FFD600)
private val CHOSEN = Color(0x99FF6D00)
private val OPPOSITE =
    ColorFilter.colorMatrix(
        ColorMatrix(
            floatArrayOf(
                -1f,
                0f,
                0f,
                0f,
                255f,
                0f,
                -1f,
                0f,
                0f,
                255f,
                0f,
                0f,
                -1f,
                0f,
                255f,
                0f,
                0f,
                0f,
                1f,
                0f,
            ),
        ),
    )

/** What is left of a swipe goes to no other file. */
private val keepsSwipes =
    object : NestedScrollConnection {
        override fun onPostScroll(
            consumed: Offset,
            available: Offset,
            source: NestedScrollSource,
        ) = Offset(available.x, 0f)

        override suspend fun onPostFling(
            consumed: Velocity,
            available: Velocity,
        ) = Velocity(available.x, 0f)
    }

/** One page under the other, as wide as the pane. */
@Composable
internal fun PdfScroll(
    reader: PdfReader,
    list: LazyListState,
    onTap: (PdfLink?) -> Unit,
    modifier: Modifier = Modifier,
) = BoxWithConstraints(modifier.fillMaxSize().clipToBounds()) {
    val density = LocalDensity.current
    val width = constraints.maxWidth.toFloat()
    val height = constraints.maxHeight.toFloat()
    var left by remember { mutableFloatStateOf(0f) }
    // The page gone to stays the page while nobody scrolls: the last one never comes to the top.
    var held by remember { mutableStateOf<Int?>(reader.page) }

    fun larger(
        by: Float,
        at: Offset,
    ) {
        val before = reader.zoom
        val now = (before * by).coerceIn(1f, LARGEST)
        val ratio = now / before
        if (ratio == 1f) return
        left = ((left + at.x) * ratio - at.x).coerceIn(0f, width * (now - 1))
        val under = list.layoutInfo.visibleItemsInfo.lastOrNull { it.offset <= at.y }
        reader.zoom = now
        if (under != null) {
            list.requestScrollToItem(under.index, ((at.y - under.offset) * ratio - at.y).roundToInt())
        }
    }

    /** The column a finger is in fills the width. False where there is none. */
    fun fitColumn(
        index: Int,
        at: Offset,
    ): Boolean {
        val part = reader.shown(index)
        val dots = width / part.width
        val column = reader.columnAt(index, part.topLeft + at / dots) ?: return false
        val now = (part.width / (column.width + 2 * COLUMN_RIM)).coerceIn(1f, LARGEST)
        reader.zoom = now
        left = ((column.left - COLUMN_RIM - part.left) * dots * now).coerceIn(0f, width * (now - 1))
        // The line that was touched stays under the finger.
        val row =
            list.layoutInfo.visibleItemsInfo
                .firstOrNull { it.index == index }
                ?.offset ?: 0
        list.requestScrollToItem(index, ((at.y * now) - (at.y + row)).roundToInt())
        return true
    }
    LaunchedEffect(width, reader.zoom) { left = left.coerceIn(0f, width * (reader.zoom - 1)) }
    LaunchedEffect(reader, list) {
        launch {
            list.interactionSource.interactions
                .filterIsInstance<DragInteraction.Start>()
                .collect { held = null }
        }
        launch {
            reader.sent.collect { page ->
                held = page
                // A place that was found stands a little below the top.
                val hit = reader.hits.getOrNull(reader.hit)?.takeIf { reader.finding && it.page == page }
                val part = reader.shown(page)
                val down =
                    hit?.at?.firstOrNull()?.let { (it.top - part.top) / part.width * width * reader.zoom - height / 4 }
                        ?: 0f
                list.scrollToItem(page, down.roundToInt())
            }
        }
        snapshotFlow {
            val shown = list.layoutInfo.visibleItemsInfo
            val line = list.layoutInfo.viewportEndOffset / 3
            if (!list.canScrollForward && list.canScrollBackward) {
                shown.lastOrNull()?.index
            } else {
                shown.lastOrNull { it.offset <= line }?.index
            }
        }.collect { at -> if (at != null && held == null) reader.arrived(at) }
    }
    // What is read aloud stays in sight; not while a finger moves the page.
    LaunchedEffect(reader.speech.sentence) {
        val spoken = reader.speech.sentence ?: return@LaunchedEffect
        val text = reader.words.of(spoken.page) ?: return@LaunchedEffect
        val marks = text.blocks[spoken.block].onPage(spoken.range).flatMap(text::marks)
        if (marks.isEmpty() || list.isScrollInProgress) return@LaunchedEffect
        val part = reader.shown(spoken.page)
        val dots = width * reader.zoom / part.width
        val top = (marks.minOf { it.top } - part.top) * dots
        val bottom = (marks.maxOf { it.bottom } - part.top) * dots
        val row =
            list.layoutInfo.visibleItemsInfo
                .firstOrNull { it.index == spoken.page }
                ?.offset
        if (row != null && row + top >= height * 0.08f && row + bottom <= height * 0.75f) return@LaunchedEffect
        held = spoken.page
        list.animateScrollToItem(spoken.page, (top - height * 0.15f).roundToInt())
    }
    val sideways =
        rememberScrollableState { by ->
            left = (left - by).coerceIn(0f, width * (reader.zoom - 1))
            by
        }
    val zoomed = reader.zoom > 1f
    Box(
        Modifier
            .fillMaxSize()
            .pointerInput(reader, width, height) {
                // Two fingers before the list has them; one is the list's.
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    do {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.changes.count { it.pressed } > 1) {
                            held = null
                            larger(event.calculateZoom(), event.calculateCentroid())
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                }
            }.scrollable(sideways, Orientation.Horizontal, enabled = zoomed),
    ) {
        LazyColumn(
            Modifier
                .fillMaxSize()
                .testTag("pdf-scroll"),
            list,
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(reader.count, key = { it }) { index ->
                val part = reader.shown(index)
                val fit = IntSize(width.roundToInt(), (width * part.height / part.width).roundToInt())
                val tall = with(density) { (fit.height * reader.zoom).toDp() }
                val wide = with(density) { (width * reader.zoom).toDp() }
                Box(Modifier.requiredSize(with(density) { width.toDp() }, tall), AbsoluteAlignment.TopLeft) {
                    PageView(
                        reader,
                        index,
                        fit,
                        // Laid out wider than its row, and moved under it.
                        Modifier.wideAt(wide, tall) { -left.roundToInt() },
                        onTap,
                        onDouble = { at ->
                            val row =
                                list.layoutInfo.visibleItemsInfo
                                    .firstOrNull { it.index == index }
                                    ?.offset ?: 0
                            val here = Offset(at.x - left, at.y + row)
                            if (reader.zoom > 1f || !fitColumn(index, at)) {
                                larger(if (reader.zoom > 1f) 1f / reader.zoom else DOUBLE, here)
                            }
                        },
                    )
                }
            }
        }
    }
}

/** Laid out in a size of its own, whatever room there is, and moved sideways in it. */
private fun Modifier.wideAt(
    width: Dp,
    height: Dp,
    left: () -> Int,
) = layout { page, room ->
    val placed = page.measure(Constraints.fixed(width.roundToPx(), height.roundToPx()))
    // Told of more height than there is room for, Compose would put it in the middle: half of the rest above the top.
    layout(room.maxWidth, placed.height.coerceAtMost(room.maxHeight)) { placed.place(left(), 0) }
}

/** One page or two at a time, a swipe apart. */
@Composable
internal fun PdfTurns(
    reader: PdfReader,
    onTap: (PdfLink?) -> Unit,
    modifier: Modifier = Modifier,
) {
    val spreads = reader.spreads
    // The pages stand from left to right in every language, unless the person says otherwise.
    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
        key(spreads, reader.rightToLeft) {
            val pager = rememberPagerState(spreads.of(reader.page)) { spreads.size }
            LaunchedEffect(pager) {
                launch {
                    reader.sent.collect { page ->
                        val to = spreads.of(page)
                        // A jump that is asked for while a finger turns the page comes when that has landed.
                        snapshotFlow { pager.isScrollInProgress }.first { !it }
                        if (to != pager.currentPage) pager.scrollToPage(to)
                    }
                }
                snapshotFlow { pager.settledPage }.drop(1).collect { at ->
                    if (at != spreads.of(reader.page)) reader.arrived(spreads.pages(at).first())
                }
            }
            HorizontalPager(
                pager,
                modifier.fillMaxSize().nestedScroll(keepsSwipes).testTag("pdf-turns"),
                reverseLayout = reader.rightToLeft,
                pageSpacing = 16.dp,
            ) { spread -> Spread(reader, spreads.pages(spread), onTap) }
        }
    }
}

@Composable
private fun Spread(
    reader: PdfReader,
    pages: List<Int>,
    onTap: (PdfLink?) -> Unit,
) = BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
    val density = LocalDensity.current
    val width = constraints.maxWidth.toFloat()
    val height = constraints.maxHeight.toFloat()
    val parts = pages.map(reader::shown)
    val scale = min(width / parts.sumOf { it.width.toDouble() }.toFloat(), height / parts.maxOf { it.height })
    val zoom = reader.zoom
    val wide = parts.sumOf { it.width.toDouble() }.toFloat() * scale
    val tall = parts.maxOf { it.height } * scale
    // Each page begins at its top left.
    var left by remember { mutableFloatStateOf(0f) }
    var top by remember { mutableFloatStateOf(0f) }

    fun move(
        by: Float,
        at: Offset,
        pan: Offset,
    ) {
        val before = reader.zoom
        val now = (before * by).coerceIn(1f, LARGEST)
        val ratio = now / before

        // What is smaller than the room stands in its middle.
        fun margin(
            room: Float,
            whole: Float,
        ) = ((room - whole) / 2).coerceAtLeast(0f)
        val x = (left + at.x - margin(width, wide * before)) * ratio - at.x + margin(width, wide * now) - pan.x
        val y = (top + at.y - margin(height, tall * before)) * ratio - at.y + margin(height, tall * now) - pan.y
        left = x.coerceIn(0f, (wide * now - width).coerceAtLeast(0f))
        top = y.coerceIn(0f, (tall * now - height).coerceAtLeast(0f))
        reader.zoom = now
    }

    /** The column a finger is in fills the width. False where there is none. */
    fun fitColumn(
        index: Int,
        at: Offset,
        down: Float,
    ): Boolean {
        val part = parts.singleOrNull() ?: return false
        val column = reader.columnAt(index, part.topLeft + at / scale) ?: return false
        val now = (width / (column.width + 2 * COLUMN_RIM) / scale).coerceIn(1f, LARGEST)
        left =
            ((column.left - COLUMN_RIM - part.left) * scale * now).coerceIn(0f, (wide * now - width).coerceAtLeast(0f))
        top = (at.y * now - at.y - down).coerceIn(0f, (tall * now - height).coerceAtLeast(0f))
        reader.zoom = now
        return true
    }
    val moving = rememberTransformableState { at, by, pan, _ -> move(by, at, pan) }
    val most = (wide * zoom - width).coerceAtLeast(0f)
    val lowest = (tall * zoom - height).coerceAtLeast(0f)
    Box(
        Modifier.fillMaxSize().transformable(moving, canPan = { by ->
            // At its edge a finger that goes sideways goes on to the next page.
            val leaves = if (by.x > 0) left <= 0f else left >= most
            zoom > 1f && !(abs(by.x) > abs(by.y) && leaves)
        }),
        AbsoluteAlignment.TopLeft,
    ) {
        val ordered = if (reader.rightToLeft) pages.reversed() else pages
        var x = if (wide * zoom < width) (width - wide * zoom) / 2 else -left.coerceAtMost(most)
        for (index in ordered) {
            val part = reader.shown(index)
            val fit = IntSize((part.width * scale).roundToInt(), (part.height * scale).roundToInt())
            val here = x
            val down =
                if (tall * zoom < height) (height - part.height * scale * zoom) / 2 else -top.coerceAtMost(lowest)
            PageView(
                reader,
                index,
                fit,
                with(density) {
                    Modifier
                        .offset { IntOffset(here.roundToInt(), down.roundToInt()) }
                        .wideAt((fit.width * zoom).toDp(), (fit.height * zoom).toDp()) { 0 }
                },
                onTap,
                onDouble = { at ->
                    if (zoom > 1f || !fitColumn(index, at, down)) {
                        move(if (zoom > 1f) 1f / zoom else DOUBLE, Offset(at.x + here, at.y + down), Offset.Zero)
                    }
                },
            )
            x += part.width * scale * zoom
        }
    }
}
