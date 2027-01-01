package com.roadwaffle.ferry.ui.viewers

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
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
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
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
import com.roadwaffle.ferry.ui.viewers.pdf.PdfContents
import com.roadwaffle.ferry.ui.viewers.pdf.PdfFindBar
import com.roadwaffle.ferry.ui.viewers.pdf.PdfMenu
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.PanesButton
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ItemPlace

/** One file, shown by Ferry, and a swipe to the next one in its folder (SPEC §16.2). */
@OptIn(ExperimentalMaterial3Api::class)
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
    val slides = rememberSlideshow(ferry)
    ViewerSlideshow(slides, chrome, pager, all.orEmpty(), at)
    // Another file begins with its bars.
    LaunchedEffect(pdf) {
        chrome.hidden = false
        contents = false
    }
    Scaffold(
        Modifier.then(if (slides.playing) Modifier.keepScreenOn() else Modifier).touched {
            ferry.vaultFiles.used(
                locationId,
                archive?.path ?: at,
            )
        },
        topBar = {
            if (chrome.hidden) return@Scaffold
            if (pdf != null && pdf.finding) return@Scaffold PdfFindBar(pdf)
            TopAppBar(
                title = {
                    Column {
                        Text(lastName(at), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        all?.takeIf { it.size > 1 }?.let { all ->
                            Text(
                                // The pages of a document are counted too.
                                stringResource(
                                    if (Viewer.of(at) == Viewer.PDF) R.string.viewer_file else R.string.viewer_position,
                                    all.indexOf(at) + 1,
                                    all.size,
                                ),
                                Modifier.testTag("position"),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                    }
                },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    val shell = LocalShell.current
                    // The list stays at hand beside what is looked at.
                    if (!shell.two) PanesButton(shell)
                    if (pdf == null) {
                        if (all != null && isPicture(at) && nextPicture(all, at) != null) {
                            SlideshowButton(slides, ferry.core) { chrome.hidden = it }
                        }
                        SymbolButton(R.drawable.ic_share, R.string.share) { share(here) }
                        SymbolButton(R.drawable.ic_open_in_new, R.string.viewer_other_app) { open(here) }
                        return@TopAppBar
                    }
                    SymbolButton(R.drawable.ic_list, R.string.pdf_contents) { contents = true }
                    Box {
                        var opens by remember { mutableStateOf(false) }
                        SymbolButton(R.drawable.ic_more_vert, R.string.more) { opens = true }
                        // From its top each time, and not where it was last scrolled to.
                        DropdownMenu(opens, { opens = false }, scrollState = remember(opens) { ScrollState(0) }) {
                            PdfMenu(pdf) { opens = false }
                            val now = all?.indexOf(at) ?: 0
                            for ((by, words) in listOf(
                                1 to R.string.viewer_next_file,
                                -1 to R.string.viewer_previous_file,
                            )) {
                                if (now + by !in 0 until (all?.size ?: 0)) continue
                                Entry(words, if (by > 0) R.drawable.ic_arrow_forward else R.drawable.ic_arrow_back) {
                                    opens = false
                                    scope.launch { pager.animateScrollToPage(now + by) }
                                }
                            }
                            Entry(R.string.share, R.drawable.ic_share) {
                                opens = false
                                share(here)
                            }
                            Entry(R.string.viewer_other_app, R.drawable.ic_open_in_new) {
                                opens = false
                                open(here)
                            }
                        }
                    }
                },
            )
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
    if (contents && pdf != null) PdfContents(pdf) { contents = false }
    LaunchedEffect(at) { ferry.vaultFiles.used(locationId, archive?.path ?: at) }
    LaunchedEffect(at) { if (archive == null) quietly { ferry.core.noteRecent(locationId, at, isFolder = false) } }
}

/** Hears of every touch, and takes none. */
private fun Modifier.touched(onTouch: () -> Unit) =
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
    val viewer = Viewer.of(path)
    val space = Modifier.fillMaxSize()
    val failed = problem
    // What cannot be shown has its time like the rest, and a slideshow goes on.
    LaunchedEffect(failed, rests, slides) { if (failed != null && rests) slides?.seen = path }
    when {
        failed != null || viewer == null -> {
            // Whatever Ferry cannot show can still go to another app.
            EmptyState(
                R.drawable.ic_error,
                failed?.let { stringResource(it.headline) } ?: stringResource(R.string.viewer_cannot),
                failed?.let { stringResource(it.advice) },
                space,
                stringResource(R.string.viewer_other_app),
                onAction = onOther,
            )
        }

        viewer == Viewer.MEDIA && !rests -> {
            Box(space, Alignment.Center) { Symbol(symbolOf(path), Modifier.size(64.dp)) }
        }

        else -> {
            viewer.content(
                Viewed(ferry, locationId, path, archive, chrome.takeIf { rests }, slides.takeIf { rests }, onOther) {
                    problem =
                        it
                },
                space,
            )
        }
    }
}
