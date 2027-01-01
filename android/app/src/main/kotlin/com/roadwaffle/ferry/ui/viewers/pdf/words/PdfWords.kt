package com.roadwaffle.ferry.ui.viewers.pdf.words

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.viewers.pdf.PdfSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A part of a page's words that a person has chosen. */
internal class Selected(
    val page: Int,
    val text: PageText,
    val range: IntRange,
) {
    val words get() = text.words(range)
}

/**
 * The words of one document (SPEC §22.10), a page at a time and only in memory. Everything here is called on the main
 * thread; the work is done beside it.
 */
@Stable
internal class PdfWords(
    private val scope: CoroutineScope,
    private val source: () -> PdfSource?,
) {
    private val kept = LinkedHashMap<Int, PageText>()
    private var opened = 0
    var selected by mutableStateOf<Selected?>(null)
        private set

    /** How many pages have no words that can be read. Null until that is known. */
    var without by mutableStateOf<Int?>(null)
        private set
    private var counting: Job? = null

    /** Null where this Android gives no words, and where the page cannot be read. */
    suspend fun of(page: Int): PageText? {
        ready(page)?.let { return it }
        val from = source()?.takeIf { it.reads } ?: return null
        val now = opened
        val letters = attempt { from.page(page) { it.letters() } } ?: return null
        val made = withContext(Dispatchers.Default) { PageText.of(letters) }
        // The document was closed meanwhile, or its vault locked: nothing of it stays.
        if (now != opened) return null
        kept[page] = made
        if (kept.size > MOST_KEPT) kept.remove(kept.keys.first())
        return made
    }

    /** For a finger, which cannot wait: what was made ready when it came down. */
    fun ready(page: Int): PageText? = kept.remove(page)?.also { kept[page] = it }

    fun makeReady(page: Int) {
        if (page !in kept) scope.launch { of(page) }
    }

    /** Where the words that are looked for stand on a page. */
    suspend fun find(
        search: WordSearch,
        page: Int,
    ): List<List<Rect>> {
        val from = source()?.takeIf { it.reads } ?: return emptyList()
        if (page !in kept) {
            val raw = attempt { from.page(page) { it.words() } } ?: return emptyList()
            if (!withContext(Dispatchers.Default) { search.mayBeIn(raw) }) return emptyList()
        }
        val text = of(page) ?: return emptyList()
        return withContext(
            Dispatchers.Default,
        ) { search.matches(text.text).map(text::marks).filter { it.isNotEmpty() } }
    }

    /** Counts the pages without words, once: they are pictures, or drawn. */
    fun count() {
        if (without != null || counting?.isActive == true) return
        val from = source()?.takeIf { it.reads } ?: return
        counting =
            scope.launch {
                var found = 0
                for (page in 0 until from.count) {
                    val raw = attempt { from.page(page) { it.words() } } ?: continue
                    if (!isReadable(raw)) found++
                }
                without = found
            }
    }

    // What a person selects

    fun select(
        page: Int,
        range: IntRange?,
    ) {
        val text = ready(page)
        selected = if (text == null || range == null || range.isEmpty()) null else Selected(page, text, range)
    }

    fun selectWord(
        page: Int,
        at: Offset,
    ): Boolean {
        val word = ready(page)?.wordAt(at) ?: return false
        select(page, word)
        return true
    }

    fun clearSelection() {
        selected = null
    }

    /** The document is another one now, is closed, or its vault has locked. */
    fun forget() {
        opened++
        counting?.cancel()
        without = null
        selected = null
        kept.clear()
    }

    private suspend fun <T> attempt(work: suspend () -> T): T? {
        var made: T? = null
        quietly { made = work() }
        return made
    }

    private companion object {
        const val MOST_KEPT = 24
    }
}

/** The choices about words that hold for every document, kept by the core and the same in both panes. */
@Stable
internal object WordOptions {
    private const val TEXT_SIZE = "reading.text_size"
    private const val SPEECH_RATE = "reading.speech_rate"
    val textSizes = 60..300
    val speeds = listOf(75, 100, 125, 150, 175, 200)

    /** In percent of the system's text size. */
    var textSize by mutableIntStateOf(100)
        private set

    /** In percent of the voice's own speed. */
    var speed by mutableIntStateOf(100)
        private set

    suspend fun load(ferry: Ferry) =
        quietly {
            textSize =
                ferry.core
                    .settingInt(TEXT_SIZE)
                    .toInt()
                    .coerceIn(textSizes)
            speed =
                ferry.core
                    .settingInt(SPEECH_RATE)
                    .toInt()
                    .coerceIn(50, 200)
        }

    fun chooseTextSize(
        ferry: Ferry,
        percent: Int,
    ) {
        textSize = percent.coerceIn(textSizes)
        val kept = textSize.toLong()
        ferry.launch { ferry.core.setSettingInt(TEXT_SIZE, kept) }
    }

    fun chooseSpeed(
        ferry: Ferry,
        percent: Int,
    ) {
        speed = percent
        ferry.launch { ferry.core.setSettingInt(SPEECH_RATE, percent.toLong()) }
    }
}
