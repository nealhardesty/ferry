package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.mandatorySystemGestures
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Symbol
import kotlinx.coroutines.delay
import uniffi.ferry_ffi.ReadingLayout

/**
 * What stands at the foot of a document with the bars (SPEC §22.10): a line to go through the whole of it, the page,
 * and the way back after a jump. It lies clear of the system's gesture there, and the paper goes on under it.
 */
@Composable
internal fun PdfFoot(
    reader: PdfReader,
    /** Little height: one row instead of two. */
    isLow: Boolean,
) = Box(
    Modifier
        .fillMaxWidth()
        .background(reader.ground)
        .windowInsetsPadding(
            WindowInsets.systemBars
                .union(WindowInsets.displayCutout)
                .union(WindowInsets.mandatorySystemGestures)
                .only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom),
        ).padding(horizontal = 12.dp)
        .testTag("pdf-foot"),
    Alignment.Center,
) {
    if (isLow) {
        Row(
            Modifier.widthIn(max = WIDEST),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            PageButton(reader)
            BookLine(reader, Modifier.weight(1f))
            reader.cameFrom?.let { BackButton(reader, it, isShort = true) }
        }
        return@Box
    }
    Column(Modifier.widthIn(max = WIDEST)) {
        BookLine(reader, Modifier.fillMaxWidth().padding(horizontal = 8.dp))
        FlowRow(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            PageButton(reader)
            val from = reader.cameFrom
            val left = reader.minutesInChapter
            if (from != null) {
                BackButton(reader, from)
            } else if (left != null) {
                Text(
                    stringResource(R.string.reading_chapter_left, left),
                    Modifier.padding(horizontal = 12.dp).testTag("pdf-left"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.labelLarge,
                )
            }
        }
    }
}

private val WIDEST = 700.dp

/** "Page 12 of 240": a tap asks for another. To a screen reader it is adjustable: up and down turn the page. */
@Composable
private fun PageButton(
    reader: PdfReader,
    modifier: Modifier = Modifier,
    color: Color = Color.Transparent,
) {
    val pages = reader.onScreen
    val words =
        if (pages.size > 1) {
            stringResource(R.string.pdf_position_two, pages.first() + 1, pages.last() + 1, reader.count)
        } else {
            stringResource(R.string.viewer_page, (pages.firstOrNull() ?: 0) + 1, reader.count)
        }
    val marked = reader.bookmarkHere != null
    val state = if (marked) stringResource(R.string.pdf_bookmarked) else ""
    Pill(
        { reader.asksPage = true },
        modifier.testTag("pdf-position").semantics {
            stateDescription = state
            val last = (reader.count - 1).coerceAtLeast(0).toFloat()
            progressBarRangeInfo = ProgressBarRangeInfo(reader.page.toFloat(), 0f..last)
            setProgress { to ->
                // One step up or down is one turn, however long the document is.
                reader.turn(if (to > reader.page) 1 else -1)
                true
            }
        },
        color,
    ) {
        if (marked) {
            Symbol(R.drawable.ic_star_filled, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.primary)
        }
        Text(words, style = MaterialTheme.typography.labelLarge)
    }
}

/** After a jump: back to where it was made. */
@Composable
private fun BackButton(
    reader: PdfReader,
    from: Int,
    isShort: Boolean = false,
    color: Color = Color.Transparent,
) {
    val words = stringResource(R.string.pdf_back_to, from + 1)
    Pill(
        reader::goBack,
        if (isShort) Modifier.semantics { contentDescription = words } else Modifier,
        color,
    ) {
        Symbol(R.drawable.ic_undo, Modifier.size(18.dp))
        Text(
            if (isShort) "${from + 1}" else words,
            if (isShort) Modifier.clearAndSetSemantics {} else Modifier,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

@Composable
private fun Pill(
    onClick: () -> Unit,
    modifier: Modifier,
    /** None where it stands on a bar; over a page it has a ground of its own. */
    color: Color,
    content: @Composable () -> Unit,
) = Surface(
    onClick,
    modifier.minimumInteractiveComponentSize(),
    shape = CircleShape,
    color = color,
    contentColor = MaterialTheme.colorScheme.onSurface,
    shadowElevation = if (color == Color.Transparent) 0.dp else 2.dp,
) {
    Row(
        Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) { content() }
}

/**
 * The page's number, and the way back, while the pages have all the room. They lie over them, so they go when nothing
 * moves, except for a screen reader.
 */
@Composable
internal fun PdfPosition(
    reader: PdfReader,
    /** What stands above it would slide down as it goes, from under the finger. */
    stays: Boolean,
) {
    val context = LocalContext.current
    var shown by remember { mutableStateOf(true) }
    val from = reader.cameFrom
    val rests = stays || from != null
    LaunchedEffect(reader.stirred, rests) {
        shown = true
        if (rests || context.isSpokenTo()) return@LaunchedEffect
        delay(FADES_MS)
        shown = false
    }
    val color = MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.92f)
    if (from != null) BackButton(reader, from, color = color)
    AnimatedVisibility(shown, enter = fadeIn(), exit = fadeOut()) { PageButton(reader, color = color) }
}

private const val FADES_MS = 3_000L

/**
 * The document as a line, with a stroke where each chapter begins. A finger on it goes through the pages and sees each
 * as a small picture; the document itself follows when the finger is lifted.
 */
@Composable
private fun BookLine(
    reader: PdfReader,
    modifier: Modifier = Modifier,
) {
    var wanted by remember { mutableStateOf<Int?>(null) }
    val count = reader.count
    // Pages that lie from right to left are gone through that way too.
    val turned = reader.rightToLeft && reader.layout != ReadingLayout.CONTINUOUS
    val starts = strokes(reader.chapters)
    val name = stringResource(R.string.reading_line)
    val state = stringResource(R.string.viewer_page, reader.page + 1, count)
    val colors = MaterialTheme.colorScheme
    val knob by animateDpAsState(if (wanted == null) 14.dp else 22.dp, label = "knob")
    // From left to right in every language: it follows the pages.
    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
        BoxWithConstraints(
            modifier
                .height(40.dp)
                // At the edges of the screen a finger on it does not mean Back.
                .systemGestureExclusion()
                .testTag("pdf-line")
                .semantics {
                    contentDescription = name
                    stateDescription = state
                    progressBarRangeInfo =
                        ProgressBarRangeInfo(reader.page.toFloat(), 0f..(count - 1).coerceAtLeast(0).toFloat())
                    setProgress { to ->
                        // A chapter on or back, or a twentieth where there are none.
                        val step = (count / STEPS).coerceAtLeast(1)
                        val page = reader.page
                        reader.go(
                            if (to > page) {
                                starts.firstOrNull { it > page } ?: (page + step)
                            } else {
                                starts.lastOrNull { it < page } ?: (page - step)
                            },
                            leap = true,
                        )
                        true
                    }
                }.pointerInput(reader, count, turned) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        down.consume()
                        reader.stir()
                        wanted = pageAt(down.position.x / size.width, count, turned)
                        while (true) {
                            val now = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                            // The system took the finger for something of its own.
                            if (now.isConsumed) break
                            now.consume()
                            if (!now.pressed) {
                                wanted?.let { reader.go(it, leap = true) }
                                break
                            }
                            wanted = pageAt(now.position.x / size.width, count, turned)
                        }
                        wanted = null
                    }
                },
            Alignment.CenterStart,
        ) {
            val part = partOf(wanted ?: reader.page, count, turned)
            Canvas(Modifier.fillMaxSize()) {
                val middle = size.height / 2
                val thick = 4.dp.toPx()
                val x = size.width * part
                drawLine(
                    colors.outlineVariant,
                    Offset(0f, middle),
                    Offset(size.width, middle),
                    thick,
                    StrokeCap.Round,
                )
                drawLine(
                    colors.primary,
                    Offset(if (turned) size.width else 0f, middle),
                    Offset(x, middle),
                    thick,
                    StrokeCap.Round,
                )
                for (start in starts) {
                    val at = size.width * partOf(start, count, turned)
                    drawRoundRect(
                        colors.onSurfaceVariant,
                        Offset(at - 1.dp.toPx(), middle - 5.dp.toPx()),
                        Size(2.dp.toPx(), 10.dp.toPx()),
                        CornerRadius(1.dp.toPx()),
                    )
                }
                val round = knob.toPx() / 2
                drawCircle(
                    colors.primary,
                    round,
                    Offset(x.coerceIn(round, (size.width - round).coerceAtLeast(round)), middle),
                )
            }
            wanted?.let { page ->
                LineCard(
                    reader,
                    page,
                    Modifier.over(part),
                )
            }
        }
    }
}

private const val STEPS = 20

/** Above the line, over the finger, and never past its ends. It takes no room of its own. */
private fun Modifier.over(part: Float) =
    layout { card, room ->
        val placed = card.measure(Constraints(maxWidth = minOf(room.maxWidth, CARD.roundToPx())))
        layout(room.maxWidth, 0) {
            val x = (room.maxWidth * part - placed.width / 2f).toInt()
            placed.place(
                x.coerceIn(0, (room.maxWidth - placed.width).coerceAtLeast(0)),
                -placed.height - 28.dp.roundToPx(),
            )
        }
    }

private val CARD = 200.dp

/** The page under the finger: its picture, its number and its chapter. */
@Composable
private fun LineCard(
    reader: PdfReader,
    page: Int,
    modifier: Modifier,
) {
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(page) {
        // A finger that hurries past does not want every page.
        delay(HURRY_MS)
        picture = reader.small(page) ?: picture
    }
    Surface(
        // It lies over the page and under no finger: a screen reader has the line itself.
        modifier.clearAndSetSemantics { testTag = "pdf-line-card" },
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 6.dp,
    ) {
        Column(
            Modifier.padding(12.dp),
            Arrangement.spacedBy(4.dp),
            Alignment.CenterHorizontally,
        ) {
            val tall = if (reader.room.height < LOW_ROOM) 72.dp else 130.dp
            val frame = Modifier.height(tall).border(1.dp, MaterialTheme.colorScheme.outlineVariant)
            val there = picture
            if (there != null) {
                Image(there, null, frame.aspectRatio(there.width.toFloat() / there.height))
            } else {
                Box(frame.aspectRatio(0.72f).background(Color.White))
            }
            Text(
                stringResource(R.string.pdf_page, page + 1),
                maxLines = 1,
                style = MaterialTheme.typography.labelLarge,
            )
            reader.chapterAt(page)?.let { reader.chapters[it].title }?.takeIf(String::isNotEmpty)?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

private const val HURRY_MS = 40L
private const val LOW_ROOM = 360f
