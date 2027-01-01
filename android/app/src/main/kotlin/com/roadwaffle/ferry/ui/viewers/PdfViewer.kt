package com.roadwaffle.ferry.ui.viewers

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.focusable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.viewers.pdf.GoToPage
import com.roadwaffle.ferry.ui.viewers.pdf.PasswordDialog
import com.roadwaffle.ferry.ui.viewers.pdf.PdfPosition
import com.roadwaffle.ferry.ui.viewers.pdf.PdfReader
import com.roadwaffle.ferry.ui.viewers.pdf.PdfScroll
import com.roadwaffle.ferry.ui.viewers.pdf.PdfState
import com.roadwaffle.ferry.ui.viewers.pdf.PdfTakePages
import com.roadwaffle.ferry.ui.viewers.pdf.PdfTouches
import com.roadwaffle.ferry.ui.viewers.pdf.PdfTurns
import com.roadwaffle.ferry.ui.viewers.pdf.PeekCard
import com.roadwaffle.ferry.ui.viewers.pdf.SelfScrollBar
import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfSpeech
import com.roadwaffle.ferry.ui.viewers.pdf.words.SpeechBar
import com.roadwaffle.ferry.ui.viewers.pdf.words.SpeechTroubles
import com.roadwaffle.ferry.ui.viewers.pdf.words.TextPages
import com.roadwaffle.ferry.ui.viewers.pdf.words.TextPaper
import com.roadwaffle.ferry.ui.wide.Area
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.Shell
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.ReadingLayout

/** A document for reading (SPEC §22.10). */
@Composable
internal fun PdfViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val reader = remember(file.locationId, file.path) { PdfReader(file, scope, context) }
    val isDark = isSystemInDarkTheme()
    SideEffect { reader.systemIsDark = isDark }
    LaunchedEffect(reader) { reader.open() }
    DisposableEffect(reader) { onDispose { reader.close() } }
    val chrome = file.chrome
    // Only the file on screen counts as read, not a neighbor made ready for a swipe.
    DisposableEffect(reader, chrome, reader.state) {
        val reads = chrome != null && reader.state == PdfState.READY
        if (reads) {
            chrome.pdf = reader
            reader.beginReading()
        }
        onDispose {
            if (reads) {
                reader.endReading()
                if (chrome.pdf === reader) chrome.pdf = null
            }
        }
    }
    when (reader.state) {
        PdfState.OPENING -> Waiting(modifier)
        PdfState.READY -> Reading(reader, file, modifier)
        PdfState.UNREADABLE -> Unshown(file, R.string.pdf_unreadable, R.string.pdf_unreadable_note, modifier)
        PdfState.CANNOT_UNLOCK -> Unshown(file, R.string.pdf_locked, R.string.pdf_cannot_unlock, modifier)
        PdfState.LOCKED, PdfState.NOT_THE_PASSWORD -> Locked(reader, file.chrome != null, modifier)
    }
}

@Composable
private fun Unshown(
    file: Viewed,
    title: Int,
    note: Int,
    modifier: Modifier,
) = EmptyState(
    R.drawable.ic_error,
    stringResource(title),
    stringResource(note),
    modifier,
    stringResource(R.string.viewer_other_app),
    onAction = file.onOther,
)

@Composable
private fun Locked(
    reader: PdfReader,
    isHere: Boolean,
    modifier: Modifier,
) {
    var asks by remember { mutableStateOf(true) }
    val wrong = reader.state == PdfState.NOT_THE_PASSWORD
    EmptyState(
        R.drawable.ic_lock,
        stringResource(R.string.pdf_locked),
        stringResource(R.string.pdf_locked_note),
        modifier,
        stringResource(R.string.pdf_enter_password),
    ) { asks = true }
    if (asks && isHere) {
        // Begun anew after each try, so that nothing of the last one stays.
        var tries by remember { mutableIntStateOf(0) }
        key(tries) {
            PasswordDialog(wrong, { asks = false }) {
                tries++
                reader.unlock(it)
            }
        }
    }
}

@Composable
private fun Reading(
    reader: PdfReader,
    file: Viewed,
    modifier: Modifier,
) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val chrome = file.chrome
    val scrolls = reader.layout == ReadingLayout.CONTINUOUS
    val list = key(reader.asText) { rememberLazyListState(reader.page) }
    // Where the pages end, so that the voice's buttons cover no line.
    var voiceRoom by remember { mutableStateOf(0.dp) }
    val reads = reader.speech.state != PdfSpeech.State.OFF
    val scope = rememberCoroutineScope()
    val focus = remember { FocusRequester() }
    val touches = remember(reader, chrome, context) { PdfTouches(reader, chrome, context) }
    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    LaunchedEffect(reader) {
        file.ferry.events.collect { event ->
            val here = parentPath(file.path)
            val changed =
                when (event) {
                    // Also a folder above, which may have been moved with it.
                    is Event.FolderChanged -> {
                        event.locationId == file.locationId &&
                            (event.path == here || event.path.isEmpty() || here.startsWith("${event.path}/"))
                    }

                    is Event.ListingRefreshed -> {
                        event.changed && event.locationId == file.locationId &&
                            event.path == here
                    }

                    // The last when its location was removed.
                    is Event.SyncRunFinished, is Event.Missed, is Event.DefinitionsChanged -> {
                        true
                    }

                    else -> {
                        false
                    }
                }
            if (changed) reader.look()
        }
    }
    // Of what another app writes the core hears nothing: seen on coming back from it, and here by looking.
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(reader, lifecycle) {
        val near =
            file.ferry.places.state.value
                .location(file.locationId)
                ?.kind == LocationKind.DEVICE
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            reader.returned()
            try {
                reader.look()
                while (near) {
                    delay(LOOKS_MS)
                    reader.look()
                }
                awaitCancellation()
            } finally {
                // Android may end Ferry while it is away: Continue Reading has the page by then.
                reader.tellRecents()
            }
        }
    }
    // Someone who fell asleep over it does not find the battery empty.
    var awake by remember { mutableStateOf(true) }
    LaunchedEffect(reader.stirred) {
        awake = true
        delay(AWAKE_MS)
        awake = false
    }
    BackHandler(reader.finding) { reader.endFinding() }
    BackHandler(reader.peek != null) { reader.peek = null }
    Box(
        modifier
            .then(
                // While it is read aloud the screen may go off.
                if (awake && chrome != null && reader.speech.state != PdfSpeech.State.SPEAKING) {
                    Modifier.keepScreenOn()
                } else {
                    Modifier
                },
            )
            // What is found would else be under the keyboard.
            .then(if (reader.finding) Modifier.imePadding() else Modifier)
            .onSizeChanged { with(density) { reader.room = Size(it.width.toDp().value, it.height.toDp().value) } }
            .onPreviewKeyEvent {
                !reader.finding &&
                    reader.press(context, it, list.layoutInfo.viewportSize.height, list::dispatchRawDelta)
            }.focusRequester(focus)
            .focusable()
            .pointerInput(reader) {
                awaitPointerEventScope {
                    while (true) {
                        val fingers = awaitPointerEvent(PointerEventPass.Initial).changes
                        reader.selfScroll.isHeld = fingers.any { it.pressed }
                        reader.stir()
                    }
                }
            },
    ) {
        val above = Modifier.padding(bottom = if (reads) voiceRoom else 0.dp)
        when {
            reader.asText -> {
                TextPages(
                    reader.use,
                    reader.count,
                    reader.page,
                    remember(reader) { reader.sent.map { it.page } },
                    TextPaper(reader.paper.color, reader.paper.ink),
                    reader.search,
                    list,
                    bottom = 48.dp,
                    onArrive = reader::arrived,
                    onShowPage = {
                        reader.arrived(it)
                        reader.showAsText(false)
                    },
                    onTap = { scope.launch { touches.tap(null, 0f, 0f) } },
                    above,
                )
            }

            scrolls -> {
                PdfScroll(reader, list, touches, above)
            }

            else -> {
                PdfTurns(reader, touches, above)
            }
        }
        Column(
            Modifier.align(Alignment.BottomCenter).padding(12.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterHorizontally,
        ) {
            if (reader.replaced) Newer(reader)
            if (reader.selfScroll.isOn) SelfScrollBar(reader)
            reader.peek?.let { peek -> PeekCard(reader, peek, reader.opener(shell, area)) }
            if (reader.finding) WithoutText(reader)
            // With the bars it is in the one at the foot.
            if (chrome != null && (chrome.hidden || reader.finding)) {
                PdfPosition(reader, stays = reader.replaced || reader.selfScroll.isOn || reader.peek != null)
            }
            // The lowest of all: the number comes and goes with the pages, and the voice turns them by itself.
            if (reads) {
                SpeechBar(
                    reader.speech,
                    file.ferry,
                    hasChapters = reader.chapters.isNotEmpty(),
                    Modifier.onSizeChanged { voiceRoom = with(density) { it.height.toDp() } + 24.dp },
                )
            }
        }
    }
    if (chrome != null) SpeechTroubles(reader.speech)
    if (reader.taking && chrome != null) PdfTakePages(reader, file) { reader.taking = false }
    if (reader.asksPage && chrome != null) GoToPage(reader) { reader.asksPage = false }
    LaunchedEffect(chrome, reader.finding) { if (chrome != null && !reader.finding) focus.requestFocus() }
}

/** The same document at another page in the other pane, which is made where there is none. Not of a zip's entry. */
internal fun PdfReader.opener(
    shell: Shell,
    area: Area,
): ((Int) -> Unit)? =
    if (!canRemember) {
        null
    } else {
        { page ->
            PdfReader.opensAt[ItemPlace(file.locationId, file.path)] = page
            shell.openOther(area, then = ViewerRoute(file.locationId, file.path))
        }
    }

/** Pages that are pictures are not searched, and that is said. */
@Composable
private fun WithoutText(reader: PdfReader) {
    val without = reader.words.without?.takeIf { it > 0 } ?: return
    Surface(
        Modifier.testTag("pdf-without-text"),
        MaterialTheme.shapes.medium,
        MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 2.dp,
    ) {
        Text(
            pluralStringResource(R.plurals.pdf_without_text, without, without),
            Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

@Composable
private fun Newer(reader: PdfReader) =
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.inverseSurface) {
        Row(Modifier.padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.pdf_newer), Modifier.weight(1f, fill = false))
            TextButton({ reader.showNewer() }) {
                Text(stringResource(R.string.pdf_show), color = MaterialTheme.colorScheme.inversePrimary)
            }
        }
    }

/** The keys of SPEC §22.8. */
private fun PdfReader.press(
    context: Context,
    event: KeyEvent,
    height: Int,
    scroll: (Float) -> Float,
): Boolean {
    if (event.type != KeyEventType.KeyDown) return false
    val scrolls = asText || layout == ReadingLayout.CONTINUOUS

    fun on(by: Int): Boolean {
        stir()
        if (scrolls) scroll(by * height * MOST_OF_IT) else turn(by)
        return true
    }
    if (event.isCtrlPressed) {
        when (event.key) {
            Key.F -> beginFinding()
            Key.C -> use.copySelected(context)
            Key.Plus, Key.Equals -> zoom = (zoom * STEP).coerceAtMost(MOST_ZOOM)
            Key.Minus -> zoom = (zoom / STEP).coerceAtLeast(1f)
            Key.Zero -> zoom = 1f
            Key.DirectionUp -> go(0)
            Key.DirectionDown -> go(count - 1)
            else -> return false
        }
        return true
    }
    val ahead = if (rightToLeft && !scrolls) -1 else 1
    return when (event.key) {
        Key.DirectionRight -> true.also { turn(ahead) }
        Key.DirectionLeft -> true.also { turn(-ahead) }
        Key.DirectionDown -> if (scrolls) true.also { scroll(height * LITTLE) } else on(1)
        Key.DirectionUp -> if (scrolls) true.also { scroll(-height * LITTLE) } else on(-1)
        Key.Spacebar -> on(if (event.isShiftPressed) -1 else 1)
        Key.PageDown -> on(1)
        Key.PageUp -> on(-1)
        Key.MoveHome -> true.also { go(0) }
        Key.MoveEnd -> true.also { go(count - 1) }
        else -> false
    }
}

private const val AWAKE_MS = 600_000L
private const val LOOKS_MS = 5_000L
private const val STEP = 1.25f
private const val MOST_ZOOM = 8f
private const val MOST_OF_IT = 0.9f
private const val LITTLE = 0.15f
