package com.roadwaffle.ferry.ui.viewers

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.InfoSheet
import com.roadwaffle.ferry.ui.browse.rememberFetch
import com.roadwaffle.ferry.ui.browse.rememberSlideshow
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.browse.show
import com.roadwaffle.ferry.ui.browse.symbolOf
import com.roadwaffle.ferry.ui.browse.tapped
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.editor.rememberNotes
import com.roadwaffle.ferry.ui.viewers.pdf.OnPaper
import com.roadwaffle.ferry.ui.viewers.pdf.PdfContents
import com.roadwaffle.ferry.ui.viewers.pdf.PdfFindBar
import com.roadwaffle.ferry.ui.viewers.pdf.PdfFoot
import com.roadwaffle.ferry.ui.viewers.pdf.PdfLooks
import com.roadwaffle.ferry.ui.viewers.pdf.PdfMenu
import com.roadwaffle.ferry.ui.viewers.pdf.ground
import com.roadwaffle.ferry.ui.viewers.pdf.words.TextOptions
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.PanesButton
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemPlace

/** One file, shown by Ferry, and a swipe to the next one in its folder (SPEC §16.2). */
@Composable
fun ViewerScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onBack: () -> Unit,
    /** The zip that the file is in, when it is in one. */
    archive: ItemPlace? = null,
) {
    if (closesWithVault(ferry, locationId, isFile = true, onBack)) return
    val context = LocalContext.current
    val open = rememberFetch(ferry, archive) { files, paths -> context.show(files.single(), paths.single()) }
    val share = rememberFetch(ferry, archive) { files, paths -> context.share(files, paths) }
    // Where the last swipe led to: a phone that is turned stays there.
    var at by rememberSaveable { mutableStateOf(path) }
    val files by produceState<List<String>?>(null) {
        value = if (archive == null) ferry.around(locationId, at) else ferry.aroundIn(archive, at)
    }
    val here = listOf(ItemPlace(locationId, at))
    val chrome = remember { ViewerChrome() }
    val pdf = chrome.pdf
    val scope = rememberCoroutineScope()
    val all = files
    // Made once the files are known, so that it begins at the one that was opened.
    val pager = key(all == null) { rememberPagerState(all?.indexOf(at)?.coerceAtLeast(0) ?: 0) { all?.size ?: 0 } }
    var contents by remember { mutableStateOf(false) }
    var looks by remember { mutableStateOf(false) }
    val small = isSmallWindow()
    var informs by rememberSaveable { mutableStateOf(false) }
    val slides = rememberSlideshow(ferry)
    ViewerSlideshow(slides, chrome, pager, all.orEmpty(), at)
    // Another file begins with its bars.
    LaunchedEffect(pdf) {
        chrome.hidden = false
        contents = false
        looks = false
    }
    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    val notes = if (archive == null) rememberNotes(ferry, shell, area, locationId, at) else null
    // A phone on its side, or the lower of two panes.
    var isLow by remember { mutableStateOf(false) }
    val low = with(LocalDensity.current) { LOW.roundToPx() }
    OnPaper(pdf, isAlone = shell.immersed) {
        val ground = pdf?.ground ?: MaterialTheme.colorScheme.background
        Scaffold(
            Modifier
                .then(if (slides.playing) Modifier.keepScreenOn() else Modifier)
                .touched { ferry.vaultFiles.used(locationId, archive?.path ?: at) }
                .onSizeChanged { isLow = it.height < low },
            containerColor = ground,
            contentColor = MaterialTheme.colorScheme.onSurface,
            bottomBar = { if (pdf != null && !chrome.hidden && !pdf.finding) PdfFoot(pdf, isLow) },
            topBar = {
                if (pdf != null && pdf.finding) {
                    PdfFindBar(pdf)
                } else if (!chrome.hidden && !small) {
                    val about =
                        all?.takeIf { it.size > 1 }?.let {
                            // The pages of a document are counted too.
                            val isPdf = Viewer.of(at) == Viewer.PDF
                            stringResource(
                                if (isPdf) R.string.viewer_file else R.string.viewer_position,
                                it.indexOf(at) + 1,
                                it.size,
                            )
                        }
                    Bar(lastName(at), about, ground.takeIf { pdf != null }, onBack) {
                        if (pdf == null) {
                            // The list stays at hand beside what is looked at.
                            if (!shell.two) PanesButton(shell)
                            if (all != null && isPicture(at) && nextPicture(all, at) != null) {
                                SlideshowButton(slides, ferry.core) { chrome.hidden = it }
                            }
                            chrome.moves?.takeIf { !slides.playing }?.let { moves ->
                                SymbolButton(
                                    if (moves) R.drawable.ic_pause else R.drawable.ic_play,
                                    if (moves) R.string.slideshow_pause else R.string.slideshow_play,
                                ) { chrome.moves = !moves }
                            }
                            SymbolButton(R.drawable.ic_share, R.string.share) { share(here) }
                            if (archive == null) SymbolButton(R.drawable.ic_info, R.string.info) { informs = true }
                            SymbolButton(R.drawable.ic_open_in_new, R.string.viewer_other_app) { open(here) }
                            return@Bar
                        }
                        // Two buttons and the menu: whoever only reads wants nothing else there.
                        SymbolButton(R.drawable.ic_list, R.string.pdf_contents) { contents = true }
                        OptionsButton { looks = true }
                        Menu { onDone ->
                            PdfMenu(pdf, onDone)
                            val now = all?.indexOf(at) ?: 0
                            val files = 0 until (all?.size ?: 0)
                            if (now + 1 in files) {
                                Entry(R.string.viewer_next_file, R.drawable.ic_arrow_forward) {
                                    onDone()
                                    scope.launch { pager.animateScrollToPage(now + 1) }
                                }
                            }
                            if (now - 1 in files) {
                                Entry(R.string.viewer_previous_file, R.drawable.ic_arrow_back) {
                                    onDone()
                                    scope.launch { pager.animateScrollToPage(now - 1) }
                                }
                            }
                            if (notes != null) {
                                Entry(R.string.editor_notes, R.drawable.ic_edit_note) {
                                    onDone()
                                    notes()
                                }
                            }
                            if (!shell.two) {
                                Entry(R.string.pane_two, R.drawable.ic_splitscreen_side) {
                                    onDone()
                                    shell.openOther(area)
                                }
                            } else {
                                Entry(R.string.pane_close, R.drawable.ic_close) {
                                    onDone()
                                    shell.close(area)
                                }
                            }
                            if (archive == null) {
                                Entry(R.string.info, R.drawable.ic_info) {
                                    onDone()
                                    informs = true
                                }
                            }
                            Entry(R.string.share, R.drawable.ic_share) {
                                onDone()
                                share(here)
                            }
                            Entry(R.string.viewer_other_app, R.drawable.ic_open_in_new) {
                                onDone()
                                open(here)
                            }
                        }
                    }
                }
            },
        ) { padding ->
            val space =
                Modifier
                    .padding(padding)
                    .fillMaxSize()
                    .tapped(slides.playing && chrome.hidden) { chrome.hidden = false }
                    .testTag("viewer")
            if (all == null) return@Scaffold Waiting(space)
            LaunchedEffect(pager, all) { snapshotFlow { pager.settledPage }.collect { at = all[it] } }
            HorizontalPager(pager, space, key = { all[it] }, pageSpacing = 16.dp) { page ->
                // What plays begins when its page has come to rest, and only one plays.
                val rests = page == pager.settledPage
                Page(
                    ferry,
                    locationId,
                    all[page],
                    archive,
                    rests,
                    chrome,
                    slides.takeIf { isPicture(all[page]) },
                ) { open(listOf(ItemPlace(locationId, all[page]))) }
            }
        }
        chrome.fetching[at]?.let { fetched ->
            Box(Modifier.fillMaxSize(), Alignment.BottomCenter) {
                FetchingHere(fetched, Modifier.navigationBarsPadding())
            }
        }
        if (informs) FileInfo(ferry, locationId, at) { informs = false }
        if (contents && pdf != null) {
            // The pane is there already: a chapter does not open one.
            PdfContents(pdf, pdf.opener(shell, area).takeIf { shell.two }) { contents = false }
        }
        if (looks && pdf != null) {
            // An Android that gives no words has none to show.
            val words: (@Composable ColumnScope.() -> Unit) = { TextOptions(ferry, pdf.asText, pdf::showAsText) }
            PdfLooks(pdf, words.takeIf { pdf.source?.reads == true }) { looks = false }
        }
    }
    LaunchedEffect(at) { ferry.vaultFiles.used(locationId, archive?.path ?: at) }
    LaunchedEffect(at) { if (archive == null) quietly { ferry.core.noteRecent(locationId, at, isFolder = false) } }
}

private val LOW = 480.dp

/** Get Info, for the file that is looked at. */
@Composable
private fun FileInfo(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onDismiss: () -> Unit,
) {
    val item by produceState<BrowseItem?>(null, path) {
        quietly { value = ferry.itemAt(locationId, path) }
        if (value == null) onDismiss()
    }
    item?.let { InfoSheet(ferry, it, onDismiss) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Bar(
    name: String,
    about: String?,
    /** The pages' own, where the bar stands over some. */
    ground: Color?,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit,
) = TopAppBar(
    colors =
        ground?.let { TopAppBarDefaults.topAppBarColors(containerColor = it) } ?: TopAppBarDefaults.topAppBarColors(),
    title = {
        Column {
            Text(name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (about != null) {
                Text(
                    about,
                    Modifier.testTag("position"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.labelMedium,
                )
            }
        }
    },
    navigationIcon = { BackButton(onBack) },
    actions = actions,
)

@Composable
private fun Menu(entries: @Composable (onDone: () -> Unit) -> Unit) =
    Box {
        var opens by remember { mutableStateOf(false) }
        SymbolButton(R.drawable.ic_more_vert, R.string.more) { opens = true }
        // From its top each time, and not where it was last scrolled to.
        DropdownMenu(opens, { opens = false }, scrollState = remember(opens) { ScrollState(0) }) {
            entries { opens = false }
        }
    }

/** Two letters, which grow no further than the bar has room for. */
@Composable
private fun OptionsButton(onClick: () -> Unit) {
    val words = stringResource(R.string.reading_options)
    IconButton(onClick, Modifier.semantics { contentDescription = words }) {
        val size = with(LocalDensity.current) { 20.dp.toSp() }
        Text(
            stringResource(R.string.reading_options_short),
            Modifier.clearAndSetSemantics {},
            fontSize = size,
            lineHeight = size,
            fontWeight = FontWeight.Medium,
        )
    }
}

/** Hears of every touch, and takes none. */
internal fun Modifier.touched(onTouch: () -> Unit) =
    pointerInput(Unit) {
        awaitPointerEventScope {
            while (true) {
                awaitPointerEvent(PointerEventPass.Initial)
                onTouch()
            }
        }
    }

@Composable
private fun Entry(
    @StringRes words: Int,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
) = DropdownMenuItem({ Text(stringResource(words)) }, onClick, leadingIcon = { Symbol(icon) })

/** One file in its viewer, or why it cannot be shown. */
@Composable
internal fun Page(
    ferry: Ferry,
    locationId: Long,
    path: String,
    archive: ItemPlace?,
    rests: Boolean,
    chrome: ViewerChrome,
    slides: Slides?,
    onOther: () -> Unit,
) {
    var problem by remember { mutableStateOf<Problem?>(null) }
    val content = Viewer.of(path)?.content
    val space = Modifier.fillMaxSize()
    val failed = problem
    // What cannot be shown has its time like the rest, and a slideshow goes on.
    LaunchedEffect(failed, rests, slides) { if (failed != null && rests) slides?.seen = path }
    when {
        failed != null || content == null -> {
            // Whatever Ferry cannot show can still go to another app, but not what it could not get.
            val again = failed?.retryable == true
            EmptyState(
                R.drawable.ic_error,
                failed?.let { stringResource(it.headline) } ?: stringResource(R.string.viewer_cannot),
                failed?.let { stringResource(it.advice) },
                space,
                stringResource(if (again) R.string.try_again else R.string.viewer_other_app),
            ) { if (again) problem = null else onOther() }
        }

        Viewer.of(path) == Viewer.MEDIA && !rests -> {
            Box(space, Alignment.Center) { Symbol(symbolOf(path), Modifier.size(64.dp)) }
        }

        else -> {
            content(
                Viewed(
                    ferry,
                    locationId,
                    path,
                    archive,
                    chrome.takeIf { rests },
                    slides.takeIf { rests },
                    chrome.fetching,
                    onOther,
                ) { problem = it },
                space,
            )
        }
    }
}
