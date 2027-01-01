package com.roadwaffle.ferry.ui.viewers.pdf

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.browse.MenuItem
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import java.util.Locale
import com.roadwaffle.ferry.ui.common.Row as ListRow

private enum class ContentsPart(
    val words: Int,
) {
    CHAPTERS(R.string.pdf_contents),
    PAGES(R.string.pdf_pages),
    BOOKMARKS(R.string.pdf_bookmarks),
}

/** Where to go in a document: its own table of contents, every page small, and the pages that were marked. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PdfContents(
    reader: PdfReader,
    /** Opens a page of the document in the other pane; `null` where that is not offered. */
    onBeside: ((Int) -> Unit)?,
    onDismiss: () -> Unit,
) = Sheet(onDismiss) {
    val parts =
        ContentsPart.entries.filter {
            when (it) {
                ContentsPart.CHAPTERS -> reader.chapters.isNotEmpty()
                ContentsPart.PAGES -> true
                ContentsPart.BOOKMARKS -> reader.canBookmark
            }
        }
    var chosen by remember { mutableStateOf(parts.first()) }
    val part = if (chosen in parts) chosen else parts.first()
    val go: (Int) -> Unit = {
        onDismiss()
        reader.go(it, leap = true)
    }
    if (parts.size > 1) {
        PrimaryTabRow(parts.indexOf(part)) {
            for (one in parts) Tab(one == part, { chosen = one }, text = { Text(stringResource(one.words)) })
        }
    }
    when (part) {
        ContentsPart.CHAPTERS -> {
            ChapterList(
                reader,
                onBeside?.let { open ->
                    {
                        onDismiss()
                        open(it)
                    }
                },
                go,
            )
        }

        ContentsPart.PAGES -> {
            LazyVerticalGrid(
                GridCells.Adaptive(96.dp),
                Modifier.testTag("pdf-pages"),
                rememberLazyGridState(reader.page),
                PaddingValues(12.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                items(reader.count) { SmallPage(reader, it) { go(it) } }
            }
        }

        ContentsPart.BOOKMARKS -> {
            Bookmarks(reader, go)
        }
    }
}

@Composable
private fun ChapterList(
    reader: PdfReader,
    onBeside: ((Int) -> Unit)?,
    onGo: (Int) -> Unit,
) {
    val here = reader.chapterAt(reader.page)
    val left = reader.minutesInBook
    val list = rememberLazyListState()
    // The chapter at hand with some before it, and not at the very top.
    LaunchedEffect(Unit) { if (here != null) list.scrollToItem((here - BEFORE).coerceAtLeast(0)) }
    LazyColumn(Modifier.testTag("pdf-chapters"), list, PaddingValues(bottom = 12.dp)) {
        if (left != null) item { Note(stringResource(R.string.reading_left, timeWords(left))) }
        itemsIndexed(reader.chapters) { index, chapter ->
            var menu by remember { mutableStateOf(false) }
            val beside = stringResource(R.string.pane_open_other)
            Row(
                Modifier
                    .fillMaxWidth()
                    .combinedClickable(
                        onLongClick = if (onBeside == null) null else ({ menu = true }),
                        onLongClickLabel = beside.takeIf { onBeside != null },
                    ) { onGo(chapter.page) }
                    .semantics { selected = index == here }
                    .heightIn(min = 48.dp)
                    .padding(start = (16 + 16 * chapter.level.coerceIn(0, DEEPEST)).dp, end = 16.dp)
                    .padding(vertical = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Text(
                    chapter.title,
                    Modifier.weight(1f),
                    fontWeight = if (index == here) FontWeight.Bold else null,
                )
                Text("${chapter.page + 1}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (onBeside != null) {
                    DropdownMenu(menu, { menu = false }) {
                        MenuItem(R.string.pane_open_other, R.drawable.ic_splitscreen_side) {
                            menu = false
                            onBeside(chapter.page)
                        }
                    }
                }
            }
        }
    }
}

private const val BEFORE = 3
private const val DEEPEST = 5

/** "1 hr, 20 min", as the phone's language writes it. */
@Composable
private fun timeWords(minutes: Int): String {
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    val parts =
        listOfNotNull(
            Measure(minutes / HOUR, MeasureUnit.HOUR).takeIf { minutes >= HOUR },
            Measure(minutes % HOUR, MeasureUnit.MINUTE).takeIf { minutes < HOUR || minutes % HOUR > 0 },
        )
    return MeasureFormat
        .getInstance(locale, MeasureFormat.FormatWidth.SHORT)
        .formatMeasures(*parts.toTypedArray())
}

private const val HOUR = 60

@Composable
private fun Bookmarks(
    reader: PdfReader,
    onGo: (Int) -> Unit,
) {
    if (reader.bookmarks.isEmpty()) {
        return EmptyState(
            R.drawable.ic_star,
            stringResource(R.string.pdf_no_bookmarks),
            stringResource(R.string.pdf_no_bookmarks_note),
            Modifier.height(280.dp),
        )
    }
    LazyColumn {
        items(reader.bookmarks.size) { at ->
            val page = reader.bookmarks[at]
            ListRow(
                title = stringResource(R.string.pdf_page, page + 1),
                icon = R.drawable.ic_star_filled,
                detail = reader.chapterAt(page)?.let { reader.chapters[it].title }?.ifEmpty { null },
                onClick = { onGo(page) },
                trailing = {
                    SymbolButton(R.drawable.ic_delete, R.string.pdf_bookmark_remove) { reader.bookmark(page, false) }
                },
            )
        }
    }
}

@Composable
private fun SmallPage(
    reader: PdfReader,
    index: Int,
    onGo: () -> Unit,
) {
    val part = reader.shown(index)
    val picture by produceState<ImageBitmap?>(null, reader, index, part) { value = reader.small(index) }
    val page = stringResource(R.string.pdf_page, index + 1)
    val marked = index in reader.bookmarks
    val words = if (marked) "$page, ${stringResource(R.string.pdf_bookmarked)}" else page
    val here = index in reader.onScreen
    Column(
        Modifier.clickable(onClick = onGo).semantics(mergeDescendants = true) {
            contentDescription = words
            selected = here
        },
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val frame =
            Modifier
                .fillMaxWidth()
                .aspectRatio(part.width / part.height)
                .border(
                    if (here) 3.dp else 1.dp,
                    if (here) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
                ).background(Color.White)
        Box(frame) { picture?.let { Image(it, null, Modifier.fillMaxWidth()) } }
        Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
            if (marked) {
                Symbol(
                    R.drawable.ic_star_filled,
                    Modifier.size(14.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
            }
            Text("${index + 1}", style = MaterialTheme.typography.labelMedium)
        }
    }
}
