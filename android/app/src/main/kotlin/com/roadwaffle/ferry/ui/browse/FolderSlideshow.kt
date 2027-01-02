package com.roadwaffle.ferry.ui.browse

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.LifecycleStartEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.viewers.PaceItems
import com.roadwaffle.ferry.ui.viewers.Page
import com.roadwaffle.ferry.ui.viewers.Slides
import com.roadwaffle.ferry.ui.viewers.SlideshowPace
import com.roadwaffle.ferry.ui.viewers.Turns
import com.roadwaffle.ferry.ui.viewers.ViewerChrome
import com.roadwaffle.ferry.ui.viewers.isPicture
import com.roadwaffle.ferry.ui.viewers.slidesOf
import com.roadwaffle.ferry.ui.viewers.stepped
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalPaneWidth
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemPlace

@Composable
internal fun rememberSlideshow(ferry: Ferry): Slides {
    val slides = remember { Slides() }
    LaunchedEffect(slides) { slides.seconds = SlideshowPace.read(ferry.core) }
    return slides
}

/**
 * The slideshow of a folder (SPEC §17.4): its pictures and films, one at a time. Only the one on screen is made,
 * so a folder of thousands costs no more than one of ten. The controls stand under the picture and not over it,
 * clear of a film's own and of whatever is at the window's foot.
 */
@Composable
internal fun FolderSlideshow(
    slides: Slides,
    ferry: Ferry,
    locationId: Long,
    items: List<BrowseItem>,
    /** The picture it was opened for. */
    sight: Sight?,
    onList: () -> Unit,
    onViewer: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val files = remember(items) { slidesOf(items).map { it.path } }
    // Left behind another app, another screen or a lock, it does not go on.
    LifecycleStartEffect(slides) { onStopOrDispose { slides.stop() } }
    if (files.isEmpty()) {
        LaunchedEffect(Unit) { slides.stop() }
        return EmptyState(
            R.drawable.ic_image,
            stringResource(R.string.slideshow_none),
            stringResource(R.string.slideshow_none_body),
            modifier.testTag("slideshow-empty"),
            stringResource(R.string.slideshow_as_list),
            onAction = onList,
        )
    }
    // A phone that is turned stays at the picture it was at.
    var at by rememberSaveable { mutableStateOf(files.first()) }
    val pager = rememberPagerState(files.indexOf(at).coerceAtLeast(0)) { files.size }
    val here = pager.settledPage.coerceIn(files.indices)
    val current = files[here]
    LaunchedEffect(current) {
        at = current
        ferry.vaultFiles.used(locationId, current)
    }
    LaunchedEffect(locationId) {
        ferry.events.collect {
            if (it is Event.VaultLocked && ferry.vaultFiles.inside(it.vaultId) == locationId) {
                ferry.vaultFiles.closedBy(locationId, it.reason)
            }
        }
    }
    LaunchedEffect(sight) { sight?.let { files.indexOf(it.path) }?.takeIf { it >= 0 }?.let { pager.scrollToPage(it) } }
    val scope = rememberCoroutineScope()

    suspend fun step(by: Int) {
        val to = stepped(pager.settledPage, by, files.size)
        // Round the end it goes at once, and not past every picture of the folder.
        if (to == pager.settledPage + by) pager.animateScrollToPage(to) else pager.scrollToPage(to)
    }

    fun go(by: Int) {
        scope.launch { step(by) }
    }

    fun play() {
        slides.play()
        slides.full = true
    }
    Turns(slides, current) { if (files.size > 1) step(1) else slides.stop() }
    // The picture that comes next is fetched while this one is looked at, and no other.
    val next = files[stepped(here, 1, files.size)]
    LaunchedEffect(slides.playing, slides.seen == current, next) {
        if (slides.playing && slides.seen == current && next != current && isPicture(next)) {
            quietly {
                val job = ferry.core.openFile(locationId, next)
                try {
                    job.wait()
                } catch (stopped: CancellationException) {
                    job.cancel()
                    throw stopped
                }
            }
        }
    }
    FillsWindow(slides.full)
    BackHandler(slides.full) { slides.stop() }

    val shell = LocalShell.current
    val area = LocalArea.current
    val focus = remember { FocusRequester() }
    // The keys work at once, but only in the pane in use: asking for them in the other would make it the one.
    LaunchedEffect(slides.full) { if (shell.active == area) focus.requestFocus() }
    val controls = stringResource(R.string.slideshow_controls)
    val forward = stringResource(R.string.slideshow_next)
    val back = stringResource(R.string.slideshow_previous)
    val title = stringResource(R.string.view_slideshow)
    val position = stringResource(R.string.viewer_position, here + 1, files.size)
    val keys: (KeyEvent) -> Boolean =
        keys@{
            if (it.isCtrlPressed || it.isAltPressed) return@keys false
            val work: () -> Unit =
                when (it.key) {
                    Key.DirectionRight -> ({ go(1) })
                    Key.DirectionLeft -> ({ go(-1) })
                    Key.Spacebar -> ({ if (slides.playing) slides.playing = false else play() })
                    Key.Escape -> if (slides.full || slides.playing) slides::stop else return@keys false
                    else -> return@keys false
                }
            if (it.type == KeyEventType.KeyDown) work()
            true
        }
    Column(
        modifier
            .then(if (slides.playing) Modifier.keepScreenOn() else Modifier)
            .then(if (slides.full) Modifier.background(Color.Black) else Modifier)
            .onKeyEvent(keys),
    ) {
        if (!slides.full && items.size > files.size) {
            Text(
                stringResource(R.string.slideshow_others, items.size - files.size),
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).testTag("slideshow-others"),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                // Before the controls of a film, which take the keyboard when they come up.
                .onPreviewKeyEvent(keys)
                .focusRequester(focus)
                .focusable()
                .tapped(slides.full) { slides.full = false }
                .semantics {
                    contentDescription = title
                    stateDescription = position
                    customActions =
                        listOf(
                            CustomAccessibilityAction(forward) {
                                go(1)
                                true
                            },
                            CustomAccessibilityAction(back) {
                                go(-1)
                                true
                            },
                        )
                    if (slides.full) {
                        onClick(controls) {
                            slides.full = false
                            true
                        }
                    }
                }.testTag("slideshow"),
        ) {
            val context = LocalContext.current
            val other = rememberFetch(ferry, null) { found, paths -> context.show(found.single(), paths.single()) }
            val chrome = remember { ViewerChrome() }
            HorizontalPager(pager, Modifier.fillMaxSize(), key = { files[it] }) { page ->
                val path = files[page]
                Page(
                    ferry,
                    locationId,
                    path,
                    archive = null,
                    rests = page == here,
                    chrome,
                    slides,
                ) { other(listOf(ItemPlace(locationId, path))) }
            }
        }
        if (!slides.full) {
            Controls(
                slides,
                lastName(current),
                position,
                onStep = ::go,
                onPlay = { if (slides.playing) slides.playing = false else play() },
                onPace = {
                    slides.seconds = it
                    scope.launch { SlideshowPace.keep(ferry.core, it) }
                },
                onViewer = { onViewer(current) },
            )
        }
    }
}

/** Brings the controls back with a touch that is no swipe and no pinch, and takes nothing from the picture. */
internal fun Modifier.tapped(
    enabled: Boolean,
    onTap: () -> Unit,
) = if (!enabled) {
    this
} else {
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val now = event.changes.firstOrNull { it.id == down.id }
                if (now == null || event.changes.size > 1) break
                if ((now.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                if (now.pressed) continue
                if (now.uptimeMillis - down.uptimeMillis < viewConfiguration.longPressTimeoutMillis) onTap()
                break
            }
        }
    }
}

/** With one pane, full screen is the whole window, without the system's bars. With two it is the pane. */
@Composable
private fun FillsWindow(full: Boolean) {
    val shell = LocalShell.current
    val area = LocalArea.current
    DisposableEffect(full, area) {
        if (full) shell.filled = area
        onDispose { if (full && shell.filled == area) shell.filled = null }
    }
    val window = LocalActivity.current?.window ?: return
    val whole = full && shell.immersed && shell.active == area
    DisposableEffect(window, whole) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        if (whole) {
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { if (whole) bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

@Composable
private fun Controls(
    slides: Slides,
    name: String,
    position: String,
    onStep: (Int) -> Unit,
    onPlay: () -> Unit,
    onPace: (Int) -> Unit,
    onViewer: () -> Unit,
) = Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
    @Composable
    fun Words(modifier: Modifier) =
        Row(modifier, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Text(
                name,
                Modifier.weight(1f).testTag("slideshow-name"),
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis,
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                position,
                Modifier.testTag("slideshow-position"),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.labelLarge,
            )
        }

    @Composable
    fun Buttons() {
        SymbolButton(R.drawable.ic_skip_previous, R.string.slideshow_previous) { onStep(-1) }
        SymbolButton(
            if (slides.playing) R.drawable.ic_pause else R.drawable.ic_play,
            if (slides.playing) R.string.slideshow_pause else R.string.slideshow_play,
            onClick = onPlay,
        )
        SymbolButton(R.drawable.ic_skip_next, R.string.slideshow_next) { onStep(1) }
        SymbolButton(R.drawable.ic_open_in_full, R.string.slideshow_full) { slides.full = true }
        Box {
            var menu by remember { mutableStateOf(false) }
            SymbolButton(R.drawable.ic_schedule, R.string.slideshow_options) { menu = true }
            DropdownMenu(menu, { menu = false }) {
                MenuItem(R.string.slideshow_viewer, R.drawable.ic_open_in_new) {
                    menu = false
                    onViewer()
                }
                PaceItems(slides.seconds) {
                    menu = false
                    onPace(it)
                }
            }
        }
    }
    // Where there is room beside the buttons the words take no height from the picture.
    if (LocalPaneWidth.current >= ONE_LINE) {
        Row(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Words(Modifier.weight(1f).padding(end = 16.dp))
            Buttons()
        }
    } else {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
            Words(Modifier.fillMaxWidth().padding(top = 8.dp))
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly) { Buttons() }
        }
    }
}

private val ONE_LINE = 560.dp
