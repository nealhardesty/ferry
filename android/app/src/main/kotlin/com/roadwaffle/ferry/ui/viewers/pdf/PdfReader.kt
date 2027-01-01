package com.roadwaffle.ferry.ui.viewers.pdf

import android.content.Context
import android.net.Uri
import android.os.SystemClock
import android.util.LruCache
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.viewers.Viewed
import com.roadwaffle.ferry.ui.viewers.fetch
import com.roadwaffle.ferry.ui.viewers.pdf.file.Chapter
import com.roadwaffle.ferry.ui.viewers.pdf.file.PdfFile
import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfSpeech
import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfWords
import com.roadwaffle.ferry.ui.viewers.pdf.words.PhoneStage
import com.roadwaffle.ferry.ui.viewers.pdf.words.PhoneVoice
import com.roadwaffle.ferry.ui.viewers.pdf.words.WordOptions
import com.roadwaffle.ferry.ui.viewers.pdf.words.WordSearch
import com.roadwaffle.ferry.ui.viewers.pdf.words.WordsUse
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.lastName
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.FileEntry
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.ReadingLayout
import uniffi.ferry_ffi.ReadingPlace
import java.io.File
import java.io.IOException

/** A page to go to, and whether the pages are seen to slide there, as when one is turned. */
internal class Jump(
    val page: Int,
    val slides: Boolean,
    /** How far down the page a link points, in points. */
    val down: Float? = null,
)

/** A look at where a link leads, and how far down that page it points, from 0 at the top to 1. */
internal data class PdfPeek(
    val page: Int,
    val part: Float = 0f,
    /** The same in points, for going there. */
    val down: Float? = null,
)

internal enum class PdfState { OPENING, READY, LOCKED, NOT_THE_PASSWORD, CANNOT_UNLOCK, UNREADABLE }

/** A place where the words that were looked for stand. */
internal class Hit(
    val page: Int,
    val at: List<Rect>,
)

/** One open PDF: its pages, how they stand, and where the person is (SPEC §22.10). Each pane has its own. */
@Stable
internal class PdfReader(
    val file: Viewed,
    private val scope: CoroutineScope,
    context: Context,
) {
    val options = file.ferry.readingOptions
    val selfScroll = SelfScroll()

    var state by mutableStateOf(PdfState.OPENING)
        private set
    var source by mutableStateOf<PdfSource?>(null)
        private set

    /** The same document once more, for what is made beside the pages: small pictures, margins, search. */
    var beside: PdfSource? = null
        private set
    var layout by mutableStateOf(ReadingLayout.CONTINUOUS)
        private set
    var page by mutableIntStateOf(0)
        private set
    var rightToLeft by mutableStateOf(false)
        private set
    var trims by mutableStateOf(false)
        private set

    /** Its words are shown instead of its pages. */
    var asText by mutableStateOf(false)
        private set

    /** Whether the system is dark, for the automatic paper. */
    var systemIsDark by mutableStateOf(false)
    val paper get() = options.paper.shown(systemIsDark)

    /** The document's own table of contents, once it has been read. */
    var chapters by mutableStateOf<List<Chapter>>(emptyList())
        private set
    var peek by mutableStateOf<PdfPeek?>(null)

    /** Whether Save or Print Pages is on screen. */
    var taking by mutableStateOf(false)

    /** The question for a page by its number. */
    var asksPage by mutableStateOf(false)

    /** How long a page takes this person, once enough were read. */
    private var pageMs by mutableStateOf<Long?>(null)

    /** The file is not at its path any more: it can be read on, and nothing more is written down. */
    var isLost by mutableStateOf(false)
        private set
    var bookmarks by mutableStateOf<List<Int>>(emptyList())
        private set
    var zoom by mutableFloatStateOf(1f)

    /** Where a link or a jump was followed from. */
    var cameFrom by mutableStateOf<Int?>(null)
        private set

    /** Another version of the file has taken its place. */
    var replaced by mutableStateOf(false)
        private set

    /** Grows with every turned page and every touch. */
    var stirred by mutableIntStateOf(0)
        private set

    /** How large the pane is, in dp. */
    var room by mutableStateOf(Size.Zero)
    var finding by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
        private set
    var hits by mutableStateOf<List<Hit>>(emptyList())
        private set
    var hit by mutableIntStateOf(0)
        private set
    var looking by mutableStateOf(false)
        private set
    val foundMore get() = hits.size >= MOST_HITS

    /** What is looked for, for the document as text. */
    var search by mutableStateOf<WordSearch?>(null)
        private set

    val count get() = source?.count ?: 0

    /** It has a place of its own, and can be opened a second time: not an entry of a zip. */
    val canRemember = file.archive == null

    private val isInVault =
        file.ferry.places.state.value.vaults
            .any { it.vault.locationId == file.locationId }

    /** Something of it may be kept on this phone: not of a vault, and not of a zip. */
    private val isKept = canRemember && !isInVault
    val canBookmark get() = isKept && !isLost
    private val at = ItemPlace(file.locationId, file.path)
    private val keeper = PdfKeeper(file.ferry, file.locationId, file.path)

    // Its own, and not the screen's: Read Aloud goes on while nothing is drawn.
    private val speaking = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val words = PdfWords(speaking) { beside }
    val speech =
        PdfSpeech(
            speaking,
            PhoneVoice(context),
            PhoneStage.of(context),
            text = words::of,
            count = { count },
            percent = { WordOptions.speed },
            title = {
                lastName(file.path).takeUnless {
                    isInVault ||
                        file.ferry.lock.state.value
                            .enabled
                }
            },
            chapterEnd = { page -> chapterEnd(chapters, page, count).takeIf { chapters.isNotEmpty() } },
        )
    val use =
        WordsUse(
            words,
            speech,
            isInVault,
            isOnScreen = { it in onScreen },
            isTaken = { page, at -> linkAt(page, at.x, at.y)?.page != null },
            onFind = { chosen ->
                beginFinding()
                find(chosen)
            },
        )
    private val sizes = mutableStateMapOf<Int, Size>()
    private val cuts = mutableStateMapOf<Int, Rect>()
    private val jumps = Channel<Jump>(Channel.CONFLATED)

    /** Where the pages are sent, by whoever shows them. */
    val sent = jumps.receiveAsFlow()
    val spreads by derivedStateOf { Spreads(count, layout, layout.isTwo && roomForTwo(shown(page).size, room)) }
    private val scrolls get() = asText || layout == ReadingLayout.CONTINUOUS
    val onScreen get() = if (scrolls) listOf(page) else spreads.pages(spreads.of(page))
    val bookmarkHere get() = onScreen.firstOrNull { it in bookmarks }

    /** A jump that the pages have not carried out yet: until then what they say of themselves does not count. */
    var heading by mutableStateOf<Int?>(null)
        private set

    private var copy: File? = null
    private var opened: FileEntry? = null
    private var isRead = false
    private var turns = 0
    private var trimming: Job? = null
    private var searching: Job? = null
    var askedForPassword = false
        private set
    private var endSeen = false
    private var told = -1
    private var since: Long? = null

    /** The picture for Continue Reading is drawn from the open document, which closes after it. */
    private var leaving: CompletableDeferred<Unit>? = null

    // Opening

    suspend fun open() {
        val core = file.ferry.core
        follow()
        WordOptions.load(file.ferry)
        if (canRemember) {
            quietly {
                val kept = core.readingPlace(file.locationId, file.path)
                layout = kept.layout
                page = kept.page.toInt()
                rightToLeft = kept.rightToLeft
                trims = kept.trimMargins
                asText = kept.asText
            }
            opensAt.remove(at)?.let { page = it }
        }
        if (isKept) quietly { bookmarks = core.readingBookmarks(file.locationId, file.path).map(UInt::toInt) }
        options.load()
        load(null)
    }

    private suspend fun load(password: String?) {
        try {
            val at = copy ?: file.fetch().also { copy = it }
            if (canRemember) quietly { opened = file.ferry.core.stat(file.locationId, file.path) }
            val found = PdfSource.open(at, password)
            if (found.count == 0) {
                found.close()
                state = PdfState.UNREADABLE
                return
            }
            beside = PdfSource.open(at, password)
            askedForPassword = password != null
            sizes[0] = found.page(0) { it.size } ?: A4
            // It may have become shorter since.
            page = page.coerceIn(0, found.count - 1)
            if (!found.reads) asText = false
            sizes[page] = found.page(page) { it.size } ?: A4
            source = found
            state = PdfState.READY
            scope.launch { lookInside(at, password) }
        } catch (locked: PdfLocked) {
            state =
                when {
                    !locked.canUnlock -> PdfState.CANNOT_UNLOCK
                    password == null -> PdfState.LOCKED
                    else -> PdfState.NOT_THE_PASSWORD
                }
            return
        } catch (_: IOException) {
            state = PdfState.UNREADABLE
            return
        }
        if (trims) trim()
        measure()
    }

    // What Ferry reads from the file by itself. There may be nothing it can read, and all else works without it.

    /** `null` where Ferry cannot read it, or counts its pages otherwise. */
    var inside by mutableStateOf<PdfFile?>(null)
        private set
    private var isInside by mutableStateOf<Boolean?>(null)
    private val pictures = mutableStateMapOf<Int, List<Rect>>()
    private val links = mutableMapOf<Int, List<PdfLink>>()

    private suspend fun lookInside(
        at: File,
        password: String?,
    ) {
        var found: PdfFile? = null
        try {
            withContext(Dispatchers.IO) { found = PdfFile.open(at, password) }
            // Closed, or another version shown, while it was being read.
            if (copy != at) return
            inside = found?.takeIf { it.count == count }
            isInside = inside != null
        } finally {
            if (inside !== found) found?.close()
        }
        chapters =
            within { it.chapters() }
                .orEmpty()
                .filter { it.page in 0 until count }
                .map { it.copy(title = it.title.trim()) }
    }

    /** Asks the file itself, away from the main thread; `null` where Ferry cannot read it. */
    private suspend fun <T> within(work: (PdfFile) -> T): T? {
        val from = inside ?: return null
        return withContext(Dispatchers.IO) { work(from) }
    }

    private fun closeInside() {
        // Whatever it is asked meanwhile ends with this.
        inside?.close()
        inside = null
    }

    /** Where the pictures of a page are that keep their colors on dark paper; `null` until that is known. */
    fun picturesOn(index: Int): List<Rect>? = if (isInside == false) emptyList() else pictures[index]

    suspend fun findPictures(index: Int) {
        if (index in pictures) return
        snapshotFlow { isInside }.first { it != null }
        if (isInside == false) return
        var found = emptyList<Rect>()
        quietly {
            val size = source?.page(index) { it.size } ?: return
            found = within { it.pictures(index) }?.let { Pictures.kept(it, size) }.orEmpty()
        }
        pictures[index] = found
    }

    // Chapters, and how much is left

    /** The last line of the table of contents at or before a page. */
    fun chapterAt(page: Int): Int? = chapters.indexOfLast { it.page <= page }.takeIf { it >= 0 }

    val minutesInChapter: Int?
        get() {
            val each = pageMs ?: return null
            if (chapterAt(page) == null) return null
            return minutes(chapterEnd(chapters, page, count) - page + 1, each)
        }

    val minutesInBook: Int? get() = pageMs?.takeIf { chapters.isNotEmpty() }?.let { minutes(count - page, it) }

    /** The person went on to the next page: what the last one took them counts. Not a jump, and not a search. */
    private fun read(next: Int) {
        val pages = next - page
        val from = since
        since = SystemClock.elapsedRealtime()
        if (from == null || !isRead || !canRemember || isLost || pages !in 1..2) return
        // The time is the voice's then, or the search's.
        if (finding || speech.state != PdfSpeech.State.OFF) return
        val ms = SystemClock.elapsedRealtime() - from
        pace(ms, pages)
    }

    private fun pace(
        ms: Long,
        pages: Int,
    ) = scope.launch {
        quietly {
            pageMs =
                file.ferry.core
                    .readingPace(file.locationId, file.path, ms.toULong(), pages.toUInt())
                    ?.toLong()
        }
    }

    /** The person is back in Ferry. The time it was away is no time a page took. */
    fun returned() {
        since = SystemClock.elapsedRealtime()
    }

    /** The password is used here and kept nowhere. */
    fun unlock(password: String) = scope.launch { load(password) }

    /** The other version of the file, at the page the person is at. */
    fun showNewer() =
        scope.launch {
            endFinding()
            trimming?.cancel()
            selfScroll.stop()
            forgetWords()
            taking = false
            leaving?.await()
            val before = listOfNotNull(source, beside)
            state = PdfState.OPENING
            source = null
            copy = null
            replaced = false
            cameFrom = null
            sizes.clear()
            cuts.clear()
            smalls.evictAll()
            pictures.clear()
            links.clear()
            chapters = emptyList()
            peek = null
            closeInside()
            isInside = null
            before.forEach { quietly { it.close() } }
            load(null)
        }

    /** Something in its folder changed: whether it is this file, and whether it is still there. */
    suspend fun look() {
        if (!canRemember) return
        quietly {
            val now =
                try {
                    file.ferry.core.stat(file.locationId, file.path)
                } catch (_: FerryException.NotFound) {
                    return lose()
                }
            found()
            val then = opened ?: return
            if (now.size != then.size || now.modifiedMs != then.modifiedMs) replaced = true
        }
    }

    /**
     * The file was moved, renamed or deleted, or its location removed, while it is open. What was written under its
     * old path since goes as well. One that is only being saved anew is back after a second, and was never gone.
     */
    private fun lose() {
        if (isLost) return
        isLost = true
        // To its end, also when the document is closed meanwhile.
        file.ferry.launch {
            delay(SAVING_MS)
            val core = file.ferry.core
            try {
                core.stat(file.locationId, file.path)
                return@launch withContext(Dispatchers.Main) { found() }
            } catch (_: FerryException.NotFound) {
                // It is gone.
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                return@launch withContext(Dispatchers.Main) { found() }
            }
            keeper.settled()
            quietly { core.forgetReadingPlace(file.locationId, file.path) }
            file.ferry.readingCaches.sweep()
            file.ferry.readingCaches.tell()
        }
    }

    /** It is there, or there again. */
    private fun found() {
        if (!isLost) return
        isLost = false
        remember()
    }

    fun close() {
        trimming?.cancel()
        searching?.cancel()
        copy = null
        closeInside()
        forgetWords()
        speaking.cancel()
        val all = listOfNotNull(source, beside)
        file.ferry.launch {
            leaving?.await()
            all.forEach { quietly { it.close() } }
        }
    }

    fun beginReading() {
        isRead = true
        returned()
        remember()
        if (canRemember) pace(0, 0)
        stir()
        readers += this
    }

    fun endReading() {
        speech.stop()
        selfScroll.stop()
        peek = null
        // Two pages may have become one, or the end just come in sight.
        if (lastSeen != told) remember()
        tellRecents()
        since = null
        isRead = false
        endFinding()
        readers -= this
    }

    /** What is read aloud, and what may be known of it, while nobody looks. */
    private fun follow() {
        speaking.launch {
            file.ferry.events.collect {
                // The screen closes too, but only once it is drawn again (SPEC §10.5).
                if (it is Event.VaultLocked &&
                    file.ferry.vaultFiles.inside(it.vaultId) == file.locationId
                ) {
                    forgetWords()
                }
            }
        }
        speaking.launch {
            file.ferry.lock.state
                .map { it.enabled }
                .distinctUntilChanged()
                .collect { speech.tellAnew() }
        }
        speaking.launch {
            snapshotFlow { speech.sentence }.filterNotNull().collect {
                file.ferry.vaultFiles.used(file.locationId, file.archive?.path ?: file.path)
                if (it.page !in onScreen) go(it.page)
            }
        }
        // Only one of the two moves the pages: the one begun last.
        speaking.launch {
            snapshotFlow { speech.state }.collect { if (it == PdfSpeech.State.SPEAKING) selfScroll.stop() }
        }
        speaking.launch { snapshotFlow { selfScroll.isOn }.collect { if (it) speech.stop() } }
    }

    /** No words of it stay, and none are spoken any more. */
    private fun forgetWords() {
        speech.stop()
        words.forget()
    }

    /** Recents lists it anew, and with its picture when that has been made. */
    fun tellRecents() {
        if (!isRead || !canRemember || state != PdfState.READY) return
        val caches = file.ferry.readingCaches
        val pages = beside
        val index = page
        val part = shown(index)
        val before = leaving
        val done = CompletableDeferred<Unit>().also { leaving = it }
        file.ferry.launch {
            try {
                before?.await()
                keeper.settled()
                caches.tell()
                // Read to its end it is not listed any more, and what was listed last may have made room for it.
                caches.sweep()
                // None of what is in a vault, nor of what asked for a password.
                if (!isKept || isLost || askedForPassword || index == 0 || pages == null) return@launch
                val scale = ReadingCaches.SIDE / maxOf(part.width, part.height)
                pages
                    .draw(index, part, (part.width * scale).toInt(), (part.height * scale).toInt())
                    ?.let { caches.keep(it, at) }
                caches.tell()
            } finally {
                done.complete(Unit)
            }
        }
    }

    fun stir() {
        stirred++
    }

    private fun remember(chosen: Boolean = false) {
        if (!canRemember || isLost || state != PdfState.READY || !(isRead || chosen)) return
        told = lastSeen
        keeper.keep(
            ReadingPlace(layout, page.toUInt(), rightToLeft, trims, asText, count.toUInt(), told.toUInt()),
            chosen,
        )
    }

    /** The last page on screen: of two side by side the second, and of a scroll the end once its middle is seen. */
    private val lastSeen
        get() =
            when {
                asText -> page
                layout != ReadingLayout.CONTINUOUS -> onScreen.lastOrNull() ?: page
                endSeen -> count - 1
                else -> page
            }

    /** The scroll says whether the middle of the last page is in sight. */
    fun seesEnd(seen: Boolean) {
        endSeen = seen
        if (seen && isRead && told != count - 1) remember()
    }

    // How the pages stand

    fun choose(wanted: ReadingLayout) {
        if (wanted == layout && !asText) return
        if (wanted != ReadingLayout.CONTINUOUS) selfScroll.stop()
        asText = false
        endSeen = false
        layout = wanted
        zoom = 1f
        remember(chosen = true)
    }

    fun turnRightToLeft(on: Boolean) {
        rightToLeft = on
        remember()
    }

    fun trimMargins(on: Boolean) {
        trims = on
        remember()
        if (on) {
            trim()
        } else {
            trimming?.cancel()
            cuts.clear()
        }
    }

    fun showAsText(on: Boolean) {
        if (on) selfScroll.stop()
        asText = on
        endSeen = false
        peek = null
        words.clearSelection()
        remember()
        stir()
    }

    /** The part of a page that is shown, in its points. */
    fun shown(index: Int): Rect =
        cuts[index] ?: (sizes[index] ?: sizes[0] ?: A4).let { Rect(0f, 0f, it.width, it.height) }

    fun isMeasured(index: Int) = index in sizes

    private suspend fun measure() {
        val from = beside ?: return
        for (index in 0 until from.count) {
            if (index !in sizes) from.page(index) { it.size }?.let { sizes[index] = it }
        }
    }

    /** First the pages near by and a few from all over, which say how the document is usually printed; then the rest. */
    private fun trim() {
        trimming?.cancel()
        val from = beside ?: return
        trimming =
            scope.launch {
                val all = 0 until count
                val near = (page - NEAR..page + NEAR).filter { it in all }
                val few = all.step((count / FEW).coerceAtLeast(1)).flatMap { listOf(it, it + 1) }.filter { it in all }
                val boxes = mutableMapOf<Int, Rect?>()
                val first = (near + few).distinct()

                suspend fun look(pages: Iterable<Int>) =
                    pages.forEach {
                        if (it !in
                            boxes
                        ) {
                            boxes[it] = filled(from, it)
                        }
                    }
                look(first)
                // The title page is unlike any other.
                val usual =
                    listOf(0, 1).map { side ->
                        Trim.usual(boxes.filter { it.key % 2 == side && it.key > 0 }.values.filterNotNull())
                    }

                fun cut(pages: Iterable<Int>) =
                    pages.forEach { index ->
                        sizes[index]?.let { cuts[index] = Trim.box(it, boxes[index], usual[index % 2]) }
                    }
                cut(first)
                look(all)
                cut(all)
            }
    }

    private suspend fun filled(
        from: PdfSource,
        index: Int,
    ): Rect? {
        val size = from.page(index) { it.size } ?: return null
        sizes[index] = size
        val scale = MEASURED / maxOf(size.width, size.height)
        val picture =
            from.draw(
                index,
                Rect(0f, 0f, size.width, size.height),
                (size.width * scale).toInt(),
                (size.height * scale).toInt(),
            )
                ?: return null
        val box =
            withContext(Dispatchers.Default) {
                val dots = IntArray(picture.width * picture.height)
                picture.getPixels(dots, 0, picture.width, 0, 0, picture.width, picture.height)
                Trim.filled(picture.width, picture.height) { x, y ->
                    val dot = dots[y * picture.width + x]
                    ((dot shr 16 and 0xFF) * 3 + (dot shr 8 and 0xFF) * 6 + (dot and 0xFF)) / 10
                }
            } ?: return null
        val back = size.width / picture.width
        return Rect(box.left * back, box.top * back, box.right * back, box.bottom * back)
    }

    // Getting about

    /** The person is at another page by their own doing. */
    fun arrived(at: Int) {
        if (at == page) return
        read(at)
        page = at
        turned()
    }

    /** The pages are where they were sent, or a finger has taken them elsewhere. */
    fun landed() {
        heading = null
    }

    private fun turned() {
        turns++
        if (turns >= TURNS_BACK || page == cameFrom) cameFrom = null
        stir()
        remember()
    }

    fun turn(by: Int) {
        val to = pageAfter(by) ?: return
        read(to)
        if (++turns >= TURNS_BACK) cameFrom = null
        go(to, slides = true)
    }

    /** The page a turn on or back leads to; `null` at either end. */
    private fun pageAfter(by: Int): Int? {
        if (scrolls) return (page + by).takeIf { it in 0 until count }
        return (spreads.of(page) + by).takeIf { it in 0 until spreads.size }?.let { spreads.pages(it).first() }
    }

    /**
     * A tap at the edge the next page comes from goes on, the other goes back. A page that is zoomed in is being
     * looked at; and where there is no page to turn to the tap is like any other.
     */
    fun turnAtEdge(
        x: Float,
        width: Float,
    ): Boolean {
        if (!options.tapsEdges || scrolls || zoom > WHOLE) return false
        val by = edgeTurn(x, width, rightToLeft)
        if (by == 0 || pageAfter(by) == null) return false
        turn(by)
        return true
    }

    /** Goes to a page. [leap] remembers from where. */
    fun go(
        to: Int,
        leap: Boolean = false,
        slides: Boolean = false,
        down: Float? = null,
    ) {
        val target = to.coerceIn(0, (count - 1).coerceAtLeast(0))
        if (leap && target !in onScreen) {
            cameFrom = page
            turns = 0
        }
        page = target
        if (page == cameFrom) cameFrom = null
        heading = target
        jumps.trySend(Jump(target, slides, down))
        stir()
        remember()
    }

    fun goBack() {
        val to = cameFrom ?: return
        cameFrom = null
        go(to)
    }

    /** The column of text under a finger, in the page's points. */
    fun columnAt(
        index: Int,
        at: Offset,
    ): Rect? = words.ready(index)?.columnAt(at)

    /** The one on top, where two lie one over the other. */
    suspend fun linkAt(
        index: Int,
        x: Float,
        y: Float,
    ): PdfLink? = linksOn(index).lastOrNull { link -> link.at.any { it.inflate(LINK_ROOM).contains(Offset(x, y)) } }

    /** From the file itself: the system passes over some, and older ones say nothing of any. */
    private suspend fun linksOn(index: Int): List<PdfLink> {
        links[index]?.let { return it }
        val of = source ?: return emptyList()
        var found = emptyList<PdfLink>()
        quietly {
            found =
                within { it.links(index) }
                    ?.map { PdfLink(listOf(it.at), it.page, it.address?.let(Uri::parse), it.down) }
                    .orEmpty()
            if (found.isEmpty() && of.reads) found = of.page(index) { it.links() }.orEmpty()
        }
        // Not yet known of the file itself, it is asked again the next time.
        if (source === of && isInside != null) links[index] = found
        return found
    }

    /** What is seen of a link that is held. */
    fun peekAt(link: PdfLink) {
        val page = link.page ?: return
        val part = shown(page)
        peek = PdfPeek(page, link.down?.let { ((it - part.top) / part.height).coerceIn(0f, 1f) } ?: 0f, link.down)
    }

    private val smalls = LruCache<Pair<Int, Rect>, ImageBitmap>(SMALLS)

    /** A page, small and as it is printed: for Contents, and for the line through the book. */
    suspend fun small(index: Int): ImageBitmap? {
        val part = shown(index)
        smalls[index to part]?.let { return it }
        return beside
            ?.draw(index, part, SMALL, (SMALL * part.height / part.width).toInt())
            ?.asImageBitmap()
            ?.also { smalls.put(index to part, it) }
    }

    // Bookmarks

    fun bookmark(on: Boolean) {
        val at = if (on) page else bookmarkHere ?: return
        bookmark(at, on)
    }

    fun bookmark(
        at: Int,
        on: Boolean,
    ) = scope.launch {
        quietly {
            val now =
                file.ferry.core
                    .setReadingBookmark(file.locationId, file.path, at.toUInt(), on)
                    .map(UInt::toInt)
            bookmarks = now
            readers.filter { it.file.locationId == file.locationId && it.file.path == file.path }.forEach {
                it.bookmarks =
                    now
            }
        }
    }

    // Search

    fun beginFinding() {
        if (source?.reads != true) return
        finding = true
        words.count()
    }

    fun endFinding() {
        searching?.cancel()
        finding = false
        looking = false
        query = ""
        search = null
        hits = emptyList()
    }

    fun find(words: String) {
        searching?.cancel()
        query = words
        hits = emptyList()
        hit = 0
        looking = false
        peek = null
        val from = beside
        val wanted = WordSearch.of(words)
        search = wanted
        if (wanted == null || from == null) return
        looking = true
        searching =
            scope.launch {
                delay(TYPING_MS)
                val start = page
                for (step in 0 until from.count) {
                    val index = (start + step) % from.count
                    val here = this@PdfReader.words.find(wanted, index)
                    if (here.isEmpty()) continue
                    val first = hits.isEmpty()
                    hits = (hits + here.map { Hit(index, it) }).take(MOST_HITS)
                    if (first) showHit()
                    if (foundMore) break
                }
                looking = false
            }
    }

    fun nextHit(by: Int) {
        if (hits.isEmpty()) return
        hit = (hit + by).mod(hits.size)
        showHit()
    }

    private fun showHit() {
        val to = hits.getOrNull(hit)?.page ?: return
        if (to !in onScreen || scrolls) go(to)
    }

    companion object {
        /** The page another pane asked for, instead of the remembered one. */
        val opensAt = mutableMapOf<ItemPlace, Int>()
        private const val WHOLE = 1.01f
        private const val SAVING_MS = 1000L
        private const val SMALL = 240
        private const val SMALLS = 60
        private const val MOST_HITS = 500
        private const val TYPING_MS = 300L
        private const val TURNS_BACK = 6
        private const val NEAR = 6
        private const val FEW = 24
        private const val MEASURED = 200f
        private const val LINK_ROOM = 3f
        private val A4 = Size(595f, 842f)

        /** Every document that is being read: two panes may have the same one. */
        private val readers = mutableSetOf<PdfReader>()
    }
}
