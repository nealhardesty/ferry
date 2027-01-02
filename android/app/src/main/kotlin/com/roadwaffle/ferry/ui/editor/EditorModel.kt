package com.roadwaffle.ferry.ui.editor

import android.annotation.SuppressLint
import android.content.Context
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import androidx.lifecycle.ViewModel
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.editor.color.Language
import com.roadwaffle.ferry.ui.viewers.PageMay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.ItemPlace
import java.io.File

/** How a text stands on the screen, for every text and from one launch to the next. */
@Stable
internal class EditorLooks(
    context: Context,
) {
    private val kept = context.getSharedPreferences("editor", Context.MODE_PRIVATE)

    var numbers by mutableStateOf(kept.getBoolean(NUMBERS, true))
        private set
    var wraps by mutableStateOf(kept.getBoolean(WRAPS, true))
        private set

    fun showNumbers(on: Boolean) {
        numbers = on
        kept.edit { putBoolean(NUMBERS, on) }
    }

    fun wrap(on: Boolean) {
        wraps = on
        kept.edit { putBoolean(WRAPS, on) }
    }

    private companion object {
        const val NUMBERS = "line-numbers"
        const val WRAPS = "wrap-lines"
    }
}

/** A page that is made from a text. */
internal enum class Preview {
    MARKDOWN,
    HTML,
    SVG,
    ;

    companion object {
        fun of(path: String): Preview? =
            when (path.substringAfterLast('.', "").lowercase()) {
                "md", "markdown", "mdown" -> MARKDOWN
                "html", "htm" -> HTML
                "svg" -> SVG
                else -> null
            }
    }
}

/** One screen with a text. It lives as long as its place in the stack of screens: turning and folding change nothing. */
@Stable
internal class EditorModel(
    private val ferry: Ferry,
    locationId: Long,
    path: String,
    archive: ItemPlace?,
    /** Straight into editing. */
    editing: Boolean,
) : ViewModel() {
    val text: OpenText =
        if (archive == null) {
            ferry.texts.take(locationId, path, this)
        } else {
            val inArchive = TextInArchive { File(ferry.core.openArchiveEntry(archive, path)) }
            ferry.texts.inArchive(locationId, path, this, inArchive)
        }

    /** The keyboard is to come, once the text can be typed in. */
    var wantsKeyboard = editing

    init {
        if (editing) text.edit(this)
    }

    fun edit() {
        showsSource = true
        wantsKeyboard = true
        text.edit(this)
    }

    val isEditing: Boolean get() = text.pen === this

    /** Another pane holds the text, and this one only shows what becomes of it. */
    val isFollowing: Boolean get() = text.holder !== this

    val preview: Preview? get() = Preview.of(text.path)
    var showsSource by mutableStateOf(false)
    var may by mutableStateOf(PageMay())

    /** In a page of a larger file nobody knows which line of the file one is. */
    val countsLines: Boolean get() = text.phase == Phase.Whole

    val language: Language get() = Language.of(text.path)

    /** The copy a following pane shows. */
    var followed by mutableStateOf<FoldedText?>(null, referentialEqualityPolicy())

    /** The line at the top, for a view that is made anew. */
    var top = 0

    /** The view while there is one: the screen takes it away when it lets go of it. */
    @SuppressLint("StaticFieldLeak")
    var view: EditorView? = null

    // Find and replace

    var isFinding by mutableStateOf(false)
        private set
    var isReplacing by mutableStateOf(false)
        private set
    var query by mutableStateOf("")
    var by by mutableStateOf("")
    var matches by mutableStateOf<Matches?>(null)
        private set

    /** Which match is selected, from 0; -1 for none. */
    var at by mutableIntStateOf(-1)
        private set

    /** Where to go on once the matches are found anew. */
    private var goesOn: Int? = null

    fun find(replacing: Boolean) {
        val selected =
            view?.let {
                if (it.cursor.isSelected) {
                    it.text.substring(
                        it.cursor.left,
                        it.cursor.right,
                    )
                } else {
                    ""
                }
            }
        // What is selected is most likely what is looked for.
        if (!selected.isNullOrBlank() && selected.length < LONGEST_QUERY && '\n' !in selected && '\r' !in selected) {
            query = selected
        }
        isFinding = true
        isReplacing = replacing && isEditing
        showsSource = true
        goesOn = view?.selected?.first ?: 0
    }

    fun endFinding() {
        isFinding = false
        isReplacing = false
        matches = null
        view?.matches = null
        at = -1
    }

    /** Looks through the text as it is now. Another query, or another letter typed, ends it. */
    suspend fun look(text: FoldedText) {
        val query = query
        if (query.isEmpty()) {
            matches = null
            view?.matches = null
            at = -1
            return
        }
        val shot = text.snapshot()
        val found =
            withContext(Dispatchers.Default) {
                val plain = FoldedText.takeOut(shot)
                ensureActive()
                TextSearch.find(plain, query) { isActive }
            }
        matches = found
        val view = view ?: return
        view.matches = found
        val from = goesOn
        goesOn = null
        if (from != null) {
            val next = found.next(from)
            if (next == null) at = -1 else select(next)
        } else {
            noticeMatch()
        }
    }

    fun queryChanged(to: String) {
        query = to
        goesOn = view?.selected?.first ?: 0
    }

    fun step(by: Int) {
        val found = matches ?: return
        val selected = view?.selected ?: return
        val next = if (by > 0) found.next(selected.last + 1) else found.previous(selected.first)
        if (next != null) select(next)
    }

    private fun select(index: Int) {
        val found = matches ?: return
        at = index
        view?.select(found.start(index), found.start(index) + found.length)
    }

    /** The cursor moved: it may stand on a match, or on none. */
    fun noticeMatch() {
        val found = matches ?: return
        val selected = view?.selected ?: return
        at = found.indexOf(selected.first, selected.last + 1) ?: -1
    }

    fun replaceOne() {
        val view = view ?: return
        val selected = view.selected
        if (matches?.indexOf(selected.first, selected.last + 1) == null) return step(1)
        view.put(by)
        goesOn = selected.first + by.length
    }

    suspend fun replaceAll() {
        val view = view ?: return
        val query = query
        val by = by
        val shot = text.content.snapshot()
        val before = text.changes
        val changed =
            withContext(Dispatchers.Default) { TextSearch.replaceAll(FoldedText.takeOut(shot), query, by) }
        // Somebody typed meanwhile: that is not to be lost, and the button is there still.
        if (text.changes != before || !isEditing) return
        view.keepingPlace { text.replaceWhole(changed) }
    }

    fun revert() {
        val view = view ?: return text.revert()
        view.keepingPlace { text.revert() }
    }

    /** What may still be unsaved when the screen has gone, for a word about it. */
    var onKept: (String) -> Unit = {}

    override fun onCleared() {
        if (ferry.texts.leave(text, this)) onKept(text.name)
    }

    private companion object {
        const val LONGEST_QUERY = 200
    }
}
