package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.pluralStringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.MenuTitle
import com.roadwaffle.ferry.ui.browse.OneOfMenu
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.ItemKind

/** How long a picture stays: one setting of the app's own, for every folder (SPEC §17.4). */
internal object SlideshowPace {
    const val KEY = "app.slideshow.seconds"
    val CHOICES = listOf(2, 4, 8, 15)
    const val USUAL = 4

    /** What is kept, or the usual where nothing is or it makes no sense. */
    fun of(json: String?): Int = json?.trim()?.toIntOrNull()?.takeIf { it in CHOICES } ?: USUAL

    suspend fun read(core: CoreInterface): Int {
        var kept: String? = null
        quietly { kept = core.settingJson(KEY) }
        return of(kept)
    }

    suspend fun keep(
        core: CoreInterface,
        seconds: Int,
    ) = quietly { core.setSettingJson(KEY, seconds.toString()) }
}

/**
 * Which of a folder's files a slideshow shows: pictures and films. Sound alone has nothing to show, and what is
 * damaged or not on this device cannot be opened.
 */
internal fun slidesOf(items: List<BrowseItem>): List<BrowseItem> =
    items.filter {
        it.kind == ItemKind.FILE && !it.isDamaged && !it.isFerryInternal && it.source == null &&
            (isPicture(it.path) || isFilm(it.path))
    }

internal fun isPicture(path: String) = Viewer.of(path) == Viewer.IMAGE

internal fun isFilm(path: String) = Viewer.of(path) == Viewer.MEDIA && !isSound(path)

/** The place [by] further on among [count], round the ends. */
internal fun stepped(
    at: Int,
    by: Int,
    count: Int,
): Int = if (count == 0) 0 else Math.floorMod(at + by, count)

/** The picture after this file, past whatever is none and round the end; `null` when there is no other. */
internal fun nextPicture(
    files: List<String>,
    at: String,
): Int? {
    val here = files.indexOf(at)
    return (1 until files.size).map { stepped(here, it, files.size) }.firstOrNull { isPicture(files[it]) }
}

/** What a viewer tells the slideshow it is shown in, and asks of it. */
@Stable
class Slides {
    var playing by mutableStateOf(false)
    var full by mutableStateOf(false)
    var seconds by mutableIntStateOf(SlideshowPace.USUAL)

    /** The file that can be seen by now. Its time counts from then, however long it took to fetch. */
    var seen by mutableStateOf<String?>(null)

    /** A film has played to its end. */
    var ended by mutableStateOf<String?>(null)

    fun play() {
        ended = null
        playing = true
    }

    fun stop() {
        playing = false
        full = false
    }
}

/** Moves on once the picture on screen has had its time. A film is waited for, unless it cannot be played. */
@Composable
internal fun Turns(
    slides: Slides,
    at: String?,
    onNext: suspend () -> Unit,
) = LaunchedEffect(slides.playing, slides.seconds, at, slides.seen, slides.ended) {
    if (!slides.playing || at == null) return@LaunchedEffect
    if (slides.ended == at) {
        slides.ended = null
        onNext()
        return@LaunchedEffect
    }
    if (slides.seen != at) return@LaunchedEffect
    // Again when a finger stopped it on its way.
    while (true) {
        delay(slides.seconds * 1000L)
        try {
            onNext()
        } catch (_: CancellationException) {
            // A finger on the page ends this turn, and not the slideshow.
            currentCoroutineContext().ensureActive()
        }
    }
}

@Composable
internal fun PaceItems(
    seconds: Int,
    onChoose: (Int) -> Unit,
) = Column {
    MenuTitle(R.string.slideshow_pace)
    SlideshowPace.CHOICES.forEach { choice ->
        OneOfMenu(
            pluralStringResource(R.plurals.slideshow_seconds, choice, choice),
            "pace-$choice",
            choice == seconds,
        ) { onChoose(choice) }
    }
}
