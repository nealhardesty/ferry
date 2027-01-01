package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.roadwaffle.ferry.R
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.launch

/** What the words stand on, and the color they have. */
internal class TextPaper(
    val ground: Color,
    val ink: Color,
)

/**
 * A document as text, in letters of the reader's own size (SPEC §22.10): page after page, each under its number. It
 * begins at [page], goes where it is [sent], and says where the person is.
 */
@Composable
internal fun TextPages(
    use: WordsUse,
    count: Int,
    page: Int,
    sent: Flow<Int>,
    paper: TextPaper,
    /** What is looked for, and the page where the place at hand is. */
    search: WordSearch?,
    list: LazyListState,
    bottom: Dp,
    onArrive: (Int) -> Unit,
    onShowPage: (Int) -> Unit,
    onTap: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // The page gone to stays the page while nobody scrolls: the last one never comes to the top.
    var held by remember { mutableStateOf<Int?>(page) }
    val arrived by rememberUpdatedState(onArrive)
    val tapped by rememberUpdatedState(onTap)
    LaunchedEffect(list) {
        launch {
            list.interactionSource.interactions
                .filterIsInstance<DragInteraction.Start>()
                .collect { held = null }
        }
        launch {
            sent.collect {
                held = it
                if (list.firstVisibleItemIndex != it) list.scrollToItem(it)
            }
        }
        snapshotFlow { list.firstVisibleItemIndex }.collect { if (held == null) arrived(it) }
    }
    val clipboard = LocalClipboard.current
    val kept = remember(clipboard, use.isPrivate) { if (use.isPrivate) PrivateClipboard(clipboard) else clipboard }
    CompositionLocalProvider(LocalClipboard provides kept) {
        LazyColumn(
            modifier
                .fillMaxSize()
                .background(paper.ground)
                .pointerInput(Unit) { detectTapGestures { tapped() } }
                .testTag("pdf-text"),
            list,
            PaddingValues(bottom = bottom + 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(count, key = { it }) { index -> TextPage(use, index, paper, search) { onShowPage(index) } }
        }
    }
}

@Composable
private fun TextPage(
    use: WordsUse,
    page: Int,
    paper: TextPaper,
    search: WordSearch?,
    onShowPage: () -> Unit,
) {
    // Null until it is known; a page of its own kind stands for one that cannot be read.
    val text by produceState<Result<PageText?>?>(null, use, page) { value = Result.success(use.words.of(page)) }
    val quiet = paper.ink.copy(alpha = 0.65f)
    Column(
        Modifier.widthIn(max = 680.dp).fillMaxWidth().padding(horizontal = 22.dp, vertical = 18.dp),
        Arrangement.spacedBy((SIZE * 0.7f * WordOptions.textSize / 100).dp),
    ) {
        Text(
            stringResource(R.string.pdf_page, page + 1),
            Modifier.align(Alignment.CenterHorizontally).semantics { heading() },
            color = quiet,
            style = MaterialTheme.typography.labelMedium,
        )
        val made = text
        if (made == null) {
            // About as high as it will be, so that the pages after it do not jump when it comes.
            Spacer(Modifier.height(500.dp))
            return@Column
        }
        val blocks = made.getOrNull()?.blocks.orEmpty()
        if (blocks.isEmpty()) {
            Text(stringResource(R.string.pdf_no_text), color = quiet, style = MaterialTheme.typography.bodyMedium)
            OutlinedButton(onShowPage) { Text(stringResource(R.string.pdf_show_page), color = paper.ink) }
            return@Column
        }
        SelectionContainer {
            Column(verticalArrangement = Arrangement.spacedBy((SIZE * 0.7f * WordOptions.textSize / 100).dp)) {
                blocks.forEachIndexed { index, block ->
                    val spoken =
                        use.speech.sentence
                            ?.takeIf { it.page == page && it.block == index && use.speech.state != PdfSpeech.State.OFF }
                            ?.range
                    BlockText(block, paper, spoken, search)
                }
            }
        }
    }
}

@Composable
private fun BlockText(
    block: Block,
    paper: TextPaper,
    spoken: IntRange?,
    search: WordSearch?,
) {
    val found = remember(block, search) { search?.matches(block.text).orEmpty() }
    val shown = remember(block, spoken, found) { block.marked(spoken, found) }
    val size = (if (block.isHeading) SIZE * 1.25f else SIZE) * WordOptions.textSize / 100
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    val sight = remember { BringIntoViewRequester() }
    val above = with(LocalDensity.current) { 48.dp.toPx() }
    // What is read stays in sight, in a paragraph longer than the screen too.
    LaunchedEffect(spoken, WordOptions.textSize) {
        val at = laid?.takeIf { spoken != null && spoken.last < it.layoutInput.text.length } ?: return@LaunchedEffect
        val from = at.getBoundingBox(spoken!!.first)
        val to = at.getBoundingBox(spoken.last)
        sight.bringIntoView(Rect(0f, from.top - above, 1f, to.bottom + above))
    }
    Box(Modifier.bringIntoViewRequester(sight)) {
        Text(
            shown,
            if (block.isHeading) Modifier.semantics { heading() } else Modifier,
            color = paper.ink,
            onTextLayout = { laid = it },
            style =
                TextStyle(
                    fontFamily = FontFamily.Serif,
                    fontSize = size.sp,
                    lineHeight = (size * 1.5f).sp,
                    fontWeight = if (block.isHeading) FontWeight.Bold else FontWeight.Normal,
                    // By its own letters, whatever the phone's language is.
                    textDirection = TextDirection.Content,
                ),
        )
    }
}

private fun Block.marked(
    spoken: IntRange?,
    found: List<IntRange>,
): AnnotatedString =
    buildAnnotatedString {
        append(text)
        for (one in found) addStyle(SpanStyle(background = FOUND), one.first, one.last + 1)
        if (spoken != null) addStyle(SpanStyle(background = SPOKEN), spoken.first, spoken.last + 1)
    }

private class PrivateClipboard(
    private val of: Clipboard,
) : Clipboard by of {
    override suspend fun setClipEntry(clipEntry: ClipEntry?) {
        clipEntry?.clipData?.markPrivate()
        of.setClipEntry(clipEntry)
    }
}

private val FOUND = Color(0x80FFD600)

/** The size of the words at 100 %, which the system's own text size makes larger or smaller. */
private const val SIZE = 18f
