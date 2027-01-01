package com.roadwaffle.ferry.ui.viewers.pdf

import android.content.Context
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
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.viewers.Viewed
import com.roadwaffle.ferry.ui.viewers.fetch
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.FileEntry
import uniffi.ferry_ffi.ReadingLayout
import uniffi.ferry_ffi.ReadingPlace
import java.io.File
import java.io.IOException

internal enum class PdfState { OPENING, READY, LOCKED, NOT_THE_PASSWORD, CANNOT_UNLOCK, UNREADABLE }

/** A place where the words that were looked for stand. */
internal class Hit(
    val page: Int,
    val at: List<Rect>,
)

/** One open PDF: its pages, how they stand, and where the person is (SPEC §22.10). Each pane has its own. */
@Stable
internal class PdfReader(
    private val file: Viewed,
    private val scope: CoroutineScope,
    context: Context,
) {
    var state by mutableStateOf(PdfState.OPENING)
        private set
    var source by mutableStateOf<PdfSource?>(null)
        private set

    /** The same document once more, for what is made beside the pages: small pictures, margins, search. */
    var beside: PdfSource? = null
        private set

    /** What Android does not say of the document; null where Ferry cannot read it, or counts its pages otherwise. */
    var inside by mutableStateOf<PdfFile?>(null)
        private set
    var askedForPassword = false
        private set

    /** Whether Save or Print Pages is on screen. */
    var taking by mutableStateOf(false)
    var layout by mutableStateOf(ReadingLayout.CONTINUOUS)
        private set
    var page by mutableIntStateOf(0)
        private set
    var rightToLeft by mutableStateOf(false)
        private set
    var trims by mutableStateOf(false)
        private set
    var dark by mutableStateOf(false)
        private set
    var bookmarks by mutableStateOf<List<Int>>(emptyList())
        private set
    var zoom by mutableFloatStateOf(1f)

    /** Its words are shown instead of its pages. */
    var asText by mutableStateOf(false)
        private set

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
    val canBookmark =
        file.archive == null &&
            file.ferry.places.state.value.vaults
                .none { it.vault.locationId == file.locationId }
    private val isInVault =
        file.ferry.places.state.value.vaults
            .any { it.vault.locationId == file.locationId }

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
        )
    val ferry get() = file.ferry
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
    private val jumps = Channel<Int>(Channel.CONFLATED)

    /** Where the pages are sent, by whoever shows them. */
    val sent = jumps.receiveAsFlow()
    val spreads by derivedStateOf { Spreads(count, layout, layout.isTwo && roomForTwo(shown(page).size, room)) }
    val onScreen get() =
        if (asText ||
            layout == ReadingLayout.CONTINUOUS
        ) {
            listOf(page)
        } else {
            spreads.pages(spreads.of(page))
        }
    val bookmarkHere get() = onScreen.firstOrNull { it in bookmarks }

    private var copy: File? = null
    private var opened: FileEntry? = null
    private var isRead = false
    private var turns = 0
    private var trimming: Job? = null
    private var searching: Job? = null

    // Opening

    suspend fun open() {
        val core = file.ferry.core
        follow()
        WordOptions.load(file.ferry)
        if (file.archive == null) {
            quietly {
                val kept = core.readingPlace(file.locationId, file.path)
                layout = kept.layout
                page = kept.page.toInt()
                rightToLeft = kept.rightToLeft
                trims = kept.trimMargins
                asText = kept.asText
            }
        }
        if (canBookmark) quietly { bookmarks = core.readingBookmarks(file.locationId, file.path).map(UInt::toInt) }
        quietly { dark = core.settingBool(DARK) }
        load(null)
    }

    private suspend fun load(password: String?) {
        try {
            val at = copy ?: file.fetch().also { copy = it }
            if (file.archive == null) quietly { opened = file.ferry.core.stat(file.locationId, file.path) }
            val found = PdfSource.open(at, password)
            if (found.count == 0) {
                found.close()
                state = PdfState.UNREADABLE
                return
            }
            beside = PdfSource.open(at, password)
            sizes[0] = found.page(0) { it.size } ?: A4
            // It may have become shorter since.
            page = page.coerceIn(0, found.count - 1)
            if (!found.reads) asText = false
            sizes[page] = found.page(page) { it.size } ?: A4
            source = found
            state = PdfState.READY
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
        askedForPassword = password != null
        scope.launch { readInside(copy ?: return@launch, password) }
        measure()
        if (trims) trim()
    }

    /** Beside the pages, which do not wait for it: a file whose list of places is broken is looked through for it. */
    private suspend fun readInside(
        at: File,
        password: String?,
    ) {
        val found = withContext(Dispatchers.IO) { PdfFile.open(at, password) } ?: return
        // Another version may have been opened meanwhile.
        if (at === copy && found.count == count) inside = found else found.close()
    }

    /** The password is used here and kept nowhere. */
    fun unlock(password: String) = scope.launch { load(password) }

    /** The other version of the file, at the page the person is at. */
    fun showNewer() =
        scope.launch {
            endFinding()
            speech.stop()
            words.forget()
            trimming?.cancel()
            val before = listOfNotNull(source, beside)
            inside?.close()
            inside = null
            taking = false
            state = PdfState.OPENING
            source = null
            copy = null
            replaced = false
            cameFrom = null
            sizes.clear()
            cuts.clear()
            before.forEach { it.close() }
            load(null)
        }

    /** Something in its folder changed: whether it is this file. */
    suspend fun look() =
        quietly {
            val now = file.ferry.core.stat(file.locationId, file.path)
            val then = opened ?: return@quietly
            if (now.size != then.size || now.modifiedMs != then.modifiedMs) replaced = true
        }

    fun close() {
        trimming?.cancel()
        searching?.cancel()
        inside?.close()
        forgetWords()
        speaking.cancel()
        val all = listOfNotNull(source, beside)
        file.ferry.launch { all.forEach { it.close() } }
    }

    fun beginReading() {
        isRead = true
        remember()
        stir()
        readers += this
    }

    fun endReading() {
        isRead = false
        speech.stop()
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
    }

    /** No words of it stay, and none are spoken any more. */
    private fun forgetWords() {
        speech.stop()
        words.forget()
    }

    fun stir() {
        stirred++
    }

    private fun remember(chosen: Boolean = false) {
        if (file.archive != null || state != PdfState.READY || !(isRead || chosen)) return
        val place = ReadingPlace(layout, page.toUInt(), rightToLeft, trims, asText)
        file.ferry.launch { file.ferry.core.setReadingPlace(file.locationId, file.path, place, chosen) }
    }

    // How the pages stand

    fun choose(wanted: ReadingLayout) {
        if (wanted == layout && !asText) return
        asText = false
        layout = wanted
        zoom = 1f
        remember(chosen = true)
    }

    fun showAsText(on: Boolean) {
        asText = on
        words.clearSelection()
        stir()
        remember()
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

    /** For every document, now and later. */
    fun darken(on: Boolean) {
        dark = on
        readers.forEach { it.dark = on }
        file.ferry.launch { file.ferry.core.setSettingBool(DARK, on) }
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
        page = at
        turned()
    }

    private fun turned() {
        turns++
        if (turns > TURNS_BACK) cameFrom = null
        stir()
        remember()
    }

    fun turn(by: Int) {
        val scrolls = asText || layout == ReadingLayout.CONTINUOUS
        val to = if (scrolls) page + by else spreads.of(page) + by
        if (scrolls) {
            if (to in 0 until count) go(to)
        } else if (to in 0 until spreads.size) {
            go(spreads.pages(to).first())
        }
    }

    /** Goes to a page. [leap] remembers from where. */
    fun go(
        to: Int,
        leap: Boolean = false,
    ) {
        val target = to.coerceIn(0, (count - 1).coerceAtLeast(0))
        if (leap && target !in onScreen) {
            cameFrom = page
            turns = 0
        }
        page = target
        jumps.trySend(target)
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

    suspend fun linkAt(
        index: Int,
        x: Float,
        y: Float,
    ): PdfLink? {
        val from = source?.takeIf { it.reads } ?: return null
        return runCatching { from.page(index) { it.links() } }.getOrNull()?.firstOrNull { link ->
            link.at.any {
                it.inflate(LINK_ROOM).contains(Offset(x, y))
            }
        }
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
        val from = beside
        val wanted = WordSearch.of(words)
        search = wanted
        if (wanted == null || from == null) return
        looking = true
        searching =
            scope.launch {
                kotlinx.coroutines.delay(TYPING_MS)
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
        if (to !in onScreen || layout == ReadingLayout.CONTINUOUS) go(to)
    }

    companion object {
        const val DARK = "reading.dark_pages"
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
