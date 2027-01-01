package com.roadwaffle.ferry.ui.viewers

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.pager.PagerState
import androidx.compose.material3.DropdownMenu
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.LifecycleStartEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface

/**
 * The slideshow of the viewer: from picture to picture, past the documents, films and texts between them
 * (SPEC §22.10). It ends when a person swipes to one of those.
 */
@Composable
internal fun ViewerSlideshow(
    slides: Slides,
    chrome: ViewerChrome,
    pager: PagerState,
    files: List<String>,
    at: String,
) {
    LaunchedEffect(at) { if (!isPicture(at)) slides.stop() }
    // Stopped however it may be, the bars are there again.
    LaunchedEffect(slides.playing) { if (!slides.playing && isPicture(at)) chrome.hidden = false }
    LifecycleStartEffect(slides) { onStopOrDispose { slides.stop() } }
    BackHandler(slides.playing) { slides.stop() }
    Turns(slides, at) {
        val next = nextPicture(files, at)
        when (next) {
            null -> slides.stop()
            pager.settledPage + 1 -> pager.animateScrollToPage(next)
            else -> pager.scrollToPage(next)
        }
    }
}

/** Starts it, and while it goes stops it and sets its pace. */
@Composable
internal fun SlideshowButton(
    slides: Slides,
    core: CoreInterface,
    onHide: (Boolean) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    if (!slides.playing) {
        SymbolButton(R.drawable.ic_play, R.string.view_slideshow) {
            slides.play()
            onHide(true)
        }
        return
    }
    SymbolButton(R.drawable.ic_pause, R.string.slideshow_stop, onClick = slides::stop)
    Box {
        SymbolButton(R.drawable.ic_schedule, R.string.slideshow_options) { menu = true }
        DropdownMenu(menu, { menu = false }) {
            PaceItems(slides.seconds) {
                menu = false
                slides.seconds = it
                scope.launch { SlideshowPace.keep(core, it) }
            }
        }
    }
}
