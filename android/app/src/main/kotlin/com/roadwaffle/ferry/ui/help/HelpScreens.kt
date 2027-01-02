package com.roadwaffle.ferry.ui.help

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.LocalPaneWidth
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.ui.common.Row as ListRow

@Composable
private fun rememberPages(): List<HelpPage>? {
    val assets = LocalContext.current.assets
    return produceState<List<HelpPage>?>(null) { value = HelpBook.pages(assets) }.value
}

/** Every page, and a search over all of them. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HelpScreen(
    onBack: () -> Unit,
    onOpen: (HelpTopic, find: String) -> Unit,
) {
    val pages = rememberPages()
    var query by rememberSaveable { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    OnKey(Key.SEARCH) { focus.requestFocus() }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.help)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        if (pages == null) return@Scaffold Waiting(Modifier.padding(padding))
        Column(Modifier.padding(padding).padding(readable())) {
            SearchField(query, { query = it }, Modifier.focusRequester(focus))
            val hits = remember(pages, query) { HelpSearch.find(pages, query) }
            when {
                query.isBlank() -> {
                    LazyColumn(Modifier.testTag("help")) {
                        items(pages, key = { it.topic.id }) { page ->
                            ListRow(
                                title = page.title,
                                icon = page.topic.icon,
                                detail = page.summary,
                                onClick = { onOpen(page.topic, "") },
                            )
                        }
                        item { Note(stringResource(R.string.help_offline), Modifier.padding(vertical = 8.dp)) }
                    }
                }

                hits.isEmpty() -> {
                    EmptyState(
                        R.drawable.ic_search,
                        stringResource(R.string.help_none, query.trim()),
                        stringResource(R.string.help_none_advice),
                    )
                }

                else -> {
                    LazyColumn(Modifier.testTag("help-found")) {
                        items(hits, key = { it.page.topic.id }) { hit ->
                            HitRow(hit, HelpSearch.parts(query)) { onOpen(hit.page.topic, query.trim()) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SearchField(
    query: String,
    onQuery: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val keyboard = LocalFocusManager.current
    OutlinedTextField(
        query,
        onQuery,
        modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("help-query"),
        placeholder = { Text(stringResource(R.string.help_search)) },
        leadingIcon = { Symbol(R.drawable.ic_search) },
        trailingIcon =
            if (query.isEmpty()) {
                null
            } else {
                { SymbolButton(R.drawable.ic_close, R.string.help_search_clear) { onQuery("") } }
            },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { keyboard.clearFocus() }),
        singleLine = true,
    )
}

@Composable
private fun HitRow(
    hit: HelpHit,
    parts: List<String>,
    onClick: () -> Unit,
) {
    val style = foundStyle()

    fun shown(text: String) =
        buildAnnotatedString {
            append(text)
            HelpSearch.places(text, parts).forEach { addStyle(style, it.first, it.last + 1) }
        }
    ListItem(
        onClick = onClick,
        supportingContent = { Text(shown(hit.line)) },
        leadingContent = { Symbol(hit.page.topic.icon, tint = MaterialTheme.colorScheme.onSurfaceVariant) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    ) { Text(shown(hit.page.title)) }
}

@Composable
private fun foundStyle() =
    SpanStyle(
        background = MaterialTheme.colorScheme.tertiaryContainer,
        color = MaterialTheme.colorScheme.onTertiaryContainer,
    )

/** One page. Everything in it is text of the app's own: it grows with the phone's text size and has its colors. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HelpPageScreen(
    route: HelpPageRoute,
    onBack: () -> Unit,
    onLink: (String) -> Unit,
    onAll: () -> Unit,
) {
    val page = rememberPages()?.firstOrNull { it.topic.id == route.id }
    val scroll = rememberScrollState()
    // A page opened at a heading or at found words starts below its title: the bar then says which page it is.
    var titleEnd by remember { mutableStateOf(Int.MAX_VALUE) }
    val pastTitle by remember { derivedStateOf { scroll.value >= titleEnd } }
    Scaffold(topBar = {
        TopAppBar(
            title = {
                Text(
                    page?.title?.takeIf { pastTitle } ?: stringResource(R.string.help),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        if (page == null) return@Scaffold Waiting(Modifier.padding(padding))
        val wanted = remember(page) { page.blockAt(route.at, route.find) }
        // How far down that is, known once it is laid out.
        var top by remember { mutableStateOf<Int?>(null) }
        var arrived by rememberSaveable { mutableStateOf(false) }
        LaunchedEffect(top) {
            val to = top
            if (to == null || arrived) return@LaunchedEffect
            arrived = true
            scroll.scrollTo(to)
        }
        val look = HelpLook(HelpSearch.parts(route.find), onLink)
        Column(Modifier.padding(padding).verticalScroll(scroll).testTag("help-page")) {
            SelectionContainer {
                Column(
                    Modifier.padding(readable(READING)).padding(horizontal = 16.dp),
                    Arrangement.spacedBy(12.dp),
                ) {
                    Text(
                        page.title,
                        Modifier
                            .onPlaced { titleEnd = it.positionInParent().y.toInt() + it.size.height }
                            .padding(top = 8.dp)
                            .semantics { heading() },
                        style = MaterialTheme.typography.headlineMedium,
                    )
                    Text(
                        page.summary,
                        Modifier.padding(bottom = 4.dp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.titleMedium,
                    )
                    page.blocks.forEachIndexed { index, block ->
                        val place =
                            if (index == wanted) {
                                Modifier.onPlaced { top = it.positionInParent().y.toInt() }
                            } else {
                                Modifier
                            }
                        look.Block(block, place)
                    }
                }
            }
            HorizontalDivider(Modifier.padding(top = 24.dp))
            ListRow(
                stringResource(R.string.help_all),
                R.drawable.ic_list,
                Modifier.padding(readable(READING)),
                onClick = onAll,
            )
        }
    }
}

private val READING: Dp = 640.dp

/** Narrower than this, a table's columns are too thin to read. */
private val TABLE: Dp = 480.dp
private const val LARGE_TEXT = 1.3f

/** How the blocks of one page are drawn: what is highlighted in them, and what a link does. */
private class HelpLook(
    private val parts: List<String>,
    private val onLink: (String) -> Unit,
) {
    @Composable
    fun Block(
        block: HelpBlock,
        modifier: Modifier,
    ) = when (block) {
        is HelpBlock.Heading -> {
            Words(
                block.title,
                modifier.padding(top = 12.dp).semantics { heading() },
                if (block.level > 2) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge,
            )
        }

        is HelpBlock.Paragraph -> {
            Words(block.text, modifier)
        }

        is HelpBlock.Points -> {
            Points(block, modifier)
        }

        is HelpBlock.Callout -> {
            Callout(block, modifier)
        }

        is HelpBlock.Table -> {
            val narrow = LocalPaneWidth.current < TABLE || LocalDensity.current.fontScale > LARGE_TEXT
            if (narrow) Stacked(block, modifier) else Grid(block, modifier)
        }
    }

    @Composable
    private fun Words(
        words: HelpWords,
        modifier: Modifier = Modifier,
        style: TextStyle = MaterialTheme.typography.bodyLarge,
        color: Color = Color.Unspecified,
    ) = Text(styled(words), modifier, color, style = style)

    @Composable
    private fun styled(words: HelpWords): AnnotatedString {
        val code = SpanStyle(fontFamily = FontFamily.Monospace, background = MaterialTheme.colorScheme.surfaceVariant)
        val link =
            TextLinkStyles(
                SpanStyle(color = MaterialTheme.colorScheme.primary, textDecoration = TextDecoration.Underline),
            )
        val found = foundStyle()
        return remember(words, code, link, found) {
            buildAnnotatedString {
                append(words.text)
                for (span in words.spans) {
                    when (span.kind) {
                        HelpWords.Kind.NAME -> {
                            addStyle(SpanStyle(fontWeight = FontWeight.SemiBold), span.start, span.end)
                        }

                        HelpWords.Kind.STRESSED -> {
                            addStyle(SpanStyle(fontStyle = FontStyle.Italic), span.start, span.end)
                        }

                        HelpWords.Kind.CODE -> {
                            addStyle(code, span.start, span.end)
                        }

                        HelpWords.Kind.LINK -> {
                            val to = span.to.orEmpty()
                            addLink(LinkAnnotation.Clickable(to, link) { onLink(to) }, span.start, span.end)
                        }
                    }
                }
                HelpSearch.places(words.text, parts).forEach { addStyle(found, it.first, it.last + 1) }
            }
        }
    }

    @Composable
    private fun Points(
        block: HelpBlock.Points,
        modifier: Modifier,
    ) = Column(modifier, Arrangement.spacedBy(8.dp)) {
        block.items.forEachIndexed { index, item ->
            // A number is read before its step; a dot says nothing.
            Row(Modifier.semantics(mergeDescendants = item.links().isEmpty()) {}) {
                Text(
                    if (block.numbered) "${index + 1}." else "•",
                    Modifier
                        .widthIn(min = 24.dp)
                        .padding(end = 8.dp)
                        .then(if (block.numbered) Modifier else Modifier.clearAndSetSemantics {}),
                    style = MaterialTheme.typography.bodyLarge,
                )
                Words(item, Modifier.weight(1f))
            }
        }
    }

    @Composable
    private fun Callout(
        block: HelpBlock.Callout,
        modifier: Modifier,
    ) {
        val colors = MaterialTheme.colorScheme
        val ink = if (block.caution) colors.onErrorContainer else colors.onSecondaryContainer
        Column(
            modifier
                .fillMaxWidth()
                .background(
                    if (block.caution) colors.errorContainer else colors.secondaryContainer,
                    MaterialTheme.shapes.medium,
                ).padding(16.dp),
            Arrangement.spacedBy(4.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(if (block.caution) R.drawable.ic_warning else R.drawable.ic_info, tint = ink)
                Text(
                    stringResource(if (block.caution) R.string.help_caution else R.string.help_note),
                    color = ink,
                    style = MaterialTheme.typography.titleSmall,
                )
            }
            Words(block.text, color = ink)
        }
    }

    @Composable
    private fun Grid(
        block: HelpBlock.Table,
        modifier: Modifier,
    ) = Column(modifier) {
        @Composable
        fun cells(
            row: List<HelpWords>,
            style: TextStyle,
        ) = Row(
            Modifier.padding(vertical = 8.dp).semantics(mergeDescendants = row.all { it.links().isEmpty() }) {},
            Arrangement.spacedBy(16.dp),
        ) {
            row.forEachIndexed { index, cell -> Words(cell, Modifier.weight(if (index == 0) 2f else 3f), style) }
        }
        cells(block.head, MaterialTheme.typography.titleSmall)
        for (row in block.rows) {
            HorizontalDivider()
            cells(row, MaterialTheme.typography.bodyMedium)
        }
    }

    /** Each row by itself, one cell under the other: on a phone, or with large text. */
    @Composable
    private fun Stacked(
        block: HelpBlock.Table,
        modifier: Modifier,
    ) = Column(modifier) {
        block.rows.forEachIndexed { index, row ->
            if (index > 0) HorizontalDivider()
            Column(
                Modifier.padding(vertical = 8.dp).semantics(mergeDescendants = row.all { it.links().isEmpty() }) {},
                Arrangement.spacedBy(2.dp),
            ) {
                Words(row.first(), style = MaterialTheme.typography.titleSmall)
                row.drop(1).forEachIndexed { column, cell ->
                    if (cell.text.isEmpty()) return@forEachIndexed
                    // With two columns the second needs no name.
                    if (row.size > 2) {
                        Text(
                            block.head[column + 1].text,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.labelMedium,
                        )
                    }
                    Words(cell, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
}
