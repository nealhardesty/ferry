package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton

/** Where a link leads, without going there (SPEC §22.10). */
@Composable
internal fun PeekCard(
    reader: PdfReader,
    peek: PdfPeek,
    /** Opens a page of the document in the other pane; `null` where that cannot be. */
    onBeside: ((Int) -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val title = stringResource(R.string.pdf_page, peek.page + 1)
    Surface(
        modifier
            .widthIn(max = 460.dp)
            .testTag("pdf-peek")
            // A screen reader says that it has come.
            .semantics { paneTitle = title },
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 6.dp,
    ) {
        Column(Modifier.padding(12.dp), Arrangement.spacedBy(8.dp)) {
            Strip(reader, peek)
            FlowRow(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.padding(start = 4.dp, end = 12.dp)) {
                    Text(title, style = MaterialTheme.typography.titleSmall)
                    reader.chapterAt(peek.page)?.let { reader.chapters[it].title }?.takeIf(String::isNotEmpty)?.let {
                        Text(
                            it,
                            Modifier.widthIn(max = 200.dp),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    FilledTonalButton({
                        reader.peek = null
                        reader.go(peek.page, leap = true, down = peek.down)
                    }) { Text(stringResource(R.string.reading_go_there)) }
                    if (onBeside != null) {
                        SymbolButton(R.drawable.ic_splitscreen_side, R.string.pane_open_other) {
                            reader.peek = null
                            onBeside(peek.page)
                        }
                    }
                    SymbolButton(R.drawable.ic_close, R.string.close) { reader.peek = null }
                }
            }
        }
    }
}

/** The part of the page the link points to, as wide as the card and as printed. */
@Composable
private fun Strip(
    reader: PdfReader,
    peek: PdfPeek,
) {
    val tall = (reader.room.height * SHARE).coerceIn(LOWEST, HIGHEST).dp
    BoxWithConstraints(
        Modifier
            .fillMaxWidth()
            .height(tall)
            .clip(RoundedCornerShape(10.dp))
            .background(Color.White),
    ) {
        val wide = constraints.maxWidth
        val high = constraints.maxHeight
        val picture by produceState<ImageBitmap?>(null, peek, wide, high) {
            val page = reader.shown(peek.page)
            val seen = (high * page.width / wide).coerceAtMost(page.height)
            val top = (page.top + page.height * peek.part - RIM).coerceIn(page.top, page.bottom - seen)
            value =
                reader.beside
                    ?.draw(
                        peek.page,
                        Rect(page.left, top, page.right, top + seen),
                        wide,
                        (seen * wide / page.width).toInt(),
                    )?.asImageBitmap()
        }
        picture?.let {
            Image(
                it,
                null,
                Modifier.fillMaxWidth(),
                alignment = Alignment.TopCenter,
                contentScale = ContentScale.FillWidth,
            )
        }
    }
}

private const val SHARE = 0.35f
private const val LOWEST = 90f
private const val HIGHEST = 220f
private const val RIM = 12f
