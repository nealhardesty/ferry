package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.ui.common.Symbol
import uniffi.ferry_ffi.ReadingLayout

private val ReadingLayout.words
    get() =
        when (this) {
            ReadingLayout.CONTINUOUS -> R.string.pdf_continuous
            ReadingLayout.SINGLE -> R.string.pdf_single
            ReadingLayout.DOUBLE -> R.string.pdf_double
            ReadingLayout.DOUBLE_TITLE -> R.string.pdf_double_title
        }

/**
 * Everything about how a document looks, in one sheet (SPEC §22.10): what one *does* with it is in the menu. Nothing
 * behind it is darkened, so that the page is seen to change.
 */
@Composable
internal fun PdfLooks(
    reader: PdfReader,
    /** Show as Text and the size of its letters, which stand here once there is such a view. */
    words: (@Composable ColumnScope.() -> Unit)? = null,
    onDismiss: () -> Unit,
) = Sheet(onDismiss, dims = false) {
    val options = reader.options
    Column(
        Modifier
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding()
            .padding(bottom = 8.dp)
            .testTag("pdf-looks"),
    ) {
        SectionTitle(R.string.pdf_layout, Modifier.padding(top = 0.dp))
        Choices(ReadingLayout.entries, reader.layout.takeUnless { reader.asText }, { it.words }, reader::choose) {
            LayoutPicture(it)
        }
        SectionTitle(R.string.paper)
        Choices(ReadingPaper.entries, options.paper, { it.words }, options::choose) { PaperPicture(it) }
        Note(stringResource(R.string.paper_note))
        words?.invoke(this)
        // They are of the pages, and not of the words.
        if (reader.asText) return@Column
        SectionTitle(R.string.reading_this_document)
        Toggle(R.string.pdf_trim, reader.trims, reader::trimMargins)
        if (reader.layout != ReadingLayout.CONTINUOUS) {
            Toggle(R.string.pdf_right_to_left, reader.rightToLeft, reader::turnRightToLeft)
            Toggle(R.string.reading_edges, options.tapsEdges, options::tapEdges)
        } else {
            ListItem(
                modifier =
                    Modifier.clickable {
                        onDismiss()
                        reader.selfScroll.start()
                    },
                supportingContent = { Text(stringResource(R.string.reading_by_itself_note)) },
                trailingContent = { Symbol(R.drawable.ic_play_arrow) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            ) { Text(stringResource(R.string.reading_by_itself)) }
        }
    }
}

@Composable
internal fun Toggle(
    words: Int,
    on: Boolean,
    onChange: (Boolean) -> Unit,
) = ListItem(
    modifier = Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange),
    trailingContent = { Switch(on, onCheckedChange = null) },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
) { Text(stringResource(words)) }

/** A few choices side by side, each with a picture; one under the other where the letters are too large for that. */
@Composable
private fun <T> Choices(
    all: List<T>,
    chosen: T?,
    words: (T) -> Int,
    onChoose: (T) -> Unit,
    picture: @Composable (T) -> Unit,
) {
    val colors = MaterialTheme.colorScheme

    @Composable
    fun Modifier.choice(one: T) =
        clip(MaterialTheme.shapes.medium)
            .background(if (one == chosen) colors.secondaryContainer else Color.Transparent)
            .selectable(one == chosen, role = Role.RadioButton) { onChoose(one) }

    fun ink(one: T) = if (one == chosen) colors.onSecondaryContainer else colors.onSurface
    if (LocalDensity.current.fontScale > LARGE) {
        Column(Modifier.padding(horizontal = 8.dp).selectableGroup()) {
            for (one in all) {
                Row(
                    Modifier.choice(one).fillMaxWidth().padding(8.dp),
                    Arrangement.spacedBy(16.dp),
                    Alignment.CenterVertically,
                ) {
                    picture(one)
                    Text(stringResource(words(one)), Modifier.weight(1f), ink(one))
                    if (one == chosen) Symbol(R.drawable.ic_check, tint = ink(one))
                }
            }
        }
        return
    }
    Row(
        Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .padding(horizontal = 8.dp)
            .selectableGroup(),
        Arrangement.spacedBy(4.dp),
    ) {
        for (one in all) {
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .choice(one)
                    .padding(horizontal = 2.dp, vertical = 8.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterHorizontally,
            ) {
                picture(one)
                Text(
                    stringResource(words(one)),
                    color = ink(one),
                    style = MaterialTheme.typography.labelMedium,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

private const val LARGE = 1.3f

/** The pages as they stand in a layout. */
@Composable
private fun LayoutPicture(layout: ReadingLayout) {
    val line = MaterialTheme.colorScheme.onSurfaceVariant
    val sheet = MaterialTheme.colorScheme.surface
    val accent = MaterialTheme.colorScheme.primary
    Canvas(Modifier.size(52.dp, 40.dp)) {
        fun page(
            x: Float,
            y: Float,
            width: Float,
            height: Float,
            lines: Int,
            isTitle: Boolean = false,
        ) {
            val at = Offset(x.dp.toPx(), y.dp.toPx())
            val size = Size(width.dp.toPx(), height.dp.toPx())
            val round = CornerRadius(2.dp.toPx())
            drawRoundRect(sheet, at, size, round)
            drawRoundRect(line, at, size, round, Stroke(1.5.dp.toPx()))
            if (isTitle) {
                val wide = size.width * 0.55f
                drawLine(
                    accent,
                    at + Offset((size.width - wide) / 2, size.height * 0.4f),
                    at + Offset((size.width + wide) / 2, size.height * 0.4f),
                    3.dp.toPx(),
                )
            }
            repeat(lines) { index ->
                val y = at.y + (5 + index * 5).dp.toPx()
                val inset = 4.dp.toPx()
                val end = if (index == lines - 1) size.width * 0.6f else size.width - inset
                drawLine(line, Offset(at.x + inset, y), Offset(at.x + end, y), 1.5.dp.toPx())
            }
        }
        when (layout) {
            ReadingLayout.CONTINUOUS -> {
                // One goes on into the next, over the edge of the picture.
                clipRect {
                    page(12f, -12f, 28f, 30f, 0)
                    for (y in listOf(4f, 9f)) {
                        drawLine(
                            line,
                            Offset(16.dp.toPx(), y.dp.toPx()),
                            Offset(36.dp.toPx(), y.dp.toPx()),
                            1.5.dp.toPx(),
                        )
                    }
                    page(12f, 22f, 28f, 30f, 3)
                }
            }

            ReadingLayout.SINGLE -> {
                page(12f, 2f, 28f, 36f, 6)
            }

            ReadingLayout.DOUBLE -> {
                page(1f, 4f, 24f, 32f, 5)
                page(27f, 4f, 24f, 32f, 5)
            }

            ReadingLayout.DOUBLE_TITLE -> {
                page(1f, 10f, 16f, 21f, 0, isTitle = true)
                page(19f, 10f, 16f, 21f, 3)
                page(35f, 10f, 16f, 21f, 3)
            }
        }
    }
}

/** A little sheet of it, with a line or two. */
@Composable
private fun PaperPicture(paper: ReadingPaper) {
    val edge = MaterialTheme.colorScheme.outline
    Canvas(Modifier.width(34.dp).height(40.dp)) {
        val round = CornerRadius(5.dp.toPx())
        if (paper == ReadingPaper.AUTO) {
            sheet(ReadingPaper.WHITE, round)
            clipRect(left = size.width / 2) { sheet(ReadingPaper.BLACK, round) }
        } else {
            sheet(paper, round)
        }
        drawRoundRect(edge, cornerRadius = round, style = Stroke(1.dp.toPx()))
    }
}

private fun DrawScope.sheet(
    paper: ReadingPaper,
    round: CornerRadius,
) {
    drawRoundRect(paper.color, cornerRadius = round)
    listOf(20, 20, 13).forEachIndexed { index, wide ->
        val y = (13 + index * 7).dp.toPx()
        drawLine(paper.ink, Offset(7.dp.toPx(), y), Offset((7 + wide).dp.toPx(), y), 2.5.dp.toPx())
    }
}
