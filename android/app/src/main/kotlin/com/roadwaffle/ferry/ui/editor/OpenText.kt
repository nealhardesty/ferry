package com.roadwaffle.ferry.ui.editor

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.setValue
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable
import io.github.rosemoe.sora.text.Content
import io.github.rosemoe.sora.text.ContentListener
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.SaveMode

/** What is on screen of a file: nothing yet, why there is nothing, or its text. */
internal sealed interface Phase {
    data object Loading : Phase

    data class Failed(
        val problem: Problem,
    ) : Phase

    /** The whole text. */
    data object Whole : Phase

    /** One page of a file that is too large to edit. */
    data class Page(
        val number: Int,
        val count: Int,
        val size: Long,
        val encoding: Encoding,
    ) : Phase
}

/** How the last save went. */
internal sealed interface Saving {
    data object Idle : Saving

    data object Running : Saving

    /** Somebody else wrote the file meanwhile. Nothing was written, and the person is asked. */
    data object Changed : Saving

    /** The file is not there any more. */
    data object Gone : Saving

    data class Failed(
        val problem: Problem,
    ) : Saving
}

/** Why a text can only be read. */
internal enum class OnlyRead { READ_ONLY, TOO_LARGE }

/** Unsaved text from an earlier time, which the person is asked about. */
internal data class Offer(
    val draft: Draft,
    /** The file is another than the one the text began from. */
    val isOlder: Boolean,
)

/**
 * One text file that is open, in one pane or in two: there is one text, so that two panes cannot hold two versions
 * of it. It outlives its screens while it holds something unsaved. Everything here happens on the main thread; only
 * the long work, such as writing out megabytes, is done beside it.
 */
@Stable
internal class OpenText(
    val locationId: Long,
    path: String,
    private val store: TextStore,
    private val drafts: Drafts,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
    private val work: CoroutineDispatcher = Dispatchers.Default,
    /** The text moved to a file beside the one it was opened from. */
    private val onMoved: (from: String, to: String) -> Unit = { _, _ -> },
) {
    var path by mutableStateOf(path)
        private set
    var phase by mutableStateOf<Phase>(Phase.Loading)
        private set

    /**
     * What the editor shows and changes. Another object is another text, also where the words are the same: compared
     * by its words, the text of an empty file would never have taken the place of this one.
     */
    var content by mutableStateOf(FoldedText(""), referentialEqualityPolicy())
        private set
    var onlyRead by mutableStateOf<OnlyRead?>(null)
        private set
    var saving by mutableStateOf<Saving>(Saving.Idle)
        private set

    /** Whether there is anything that is not in the file. */
    var isDirty by mutableStateOf(false)
        private set
    var offer by mutableStateOf<Offer?>(null)
        private set

    /** The name of the conflict copy the text was saved as, until somebody has read it. */
    var savedAs by mutableStateOf<String?>(null)
        private set

    /** The file was deleted elsewhere, and what is shown are the unsaved changes alone. */
    var isMissing by mutableStateOf(false)
        private set

    /** Counts the changes, for whoever shows the same text elsewhere. */
    var changes by mutableIntStateOf(0)
        private set

    /** Counts the saves that went well. */
    var saves by mutableIntStateOf(0)
        private set

    /** Who is editing: one of the panes that show the text. */
    var pen by mutableStateOf<Any?>(null)
        private set
    private val readers = mutableStateListOf<Any>()

    /** The one pane that shows the text itself. Another has a copy that follows it. */
    val holder: Any? get() = pen ?: readers.firstOrNull()
    val isShown: Boolean get() = readers.isNotEmpty()
    val isShownTwice: Boolean get() = readers.size > 1

    val name: String get() = lastName(path)
    val canEdit: Boolean get() = phase == Phase.Whole && onlyRead == null

    /** The text as it is in the file. */
    private var saved = ""
    private var seen: Seen? = null
    var format = TextFormat()
        private set

    private var loading: Job? = null
    private var drafting: Job? = null
    private var comparing: Job? = null
    private var draftedAt = 0L

    /** Its screen closes only after this, and what is kept by then is another text's. */
    private var isLockedOut = false

    /** Somebody asked to edit before there was anything to edit. */
    private var waiting: Any? = null

    private val listener =
        object : ContentListener {
            override fun beforeReplace(content: Content) = Unit

            override fun afterInsert(
                content: Content,
                startLine: Int,
                startColumn: Int,
                endLine: Int,
                endColumn: Int,
                insertedContent: CharSequence,
            ) = changed()

            override fun afterDelete(
                content: Content,
                startLine: Int,
                startColumn: Int,
                endLine: Int,
                endColumn: Int,
                deletedContent: CharSequence,
            ) = changed()
        }

    fun open(reader: Any) {
        if (reader !in readers) readers += reader
    }

    /** A pane that closes hands the pen on, so that a text with changes is never one that nobody can save. */
    fun close(reader: Any) {
        readers -= reader
        if (waiting == reader) waiting = null
        if (pen == reader) pen = if (isDirty) readers.firstOrNull() else null
        keepNow()
    }

    fun edit(reader: Any) {
        if (phase == Phase.Loading || offer != null) waiting = reader
        if (canEdit && offer == null) pen = reader
    }

    fun stopEditing() {
        if (!isDirty) pen = null
    }

    fun load() {
        loading?.cancel()
        loading = scope.launch { read() }
    }

    private suspend fun read() {
        if (phase != Phase.Whole) phase = Phase.Loading
        try {
            val read = store.read(locationId, path)
            val mayWrite = store.mayWrite(locationId, path)
            val draft = drafts.find(locationId, path)
            when (read) {
                is ReadText.Paged -> {
                    onlyRead = OnlyRead.TOO_LARGE
                    seen = read.seen
                    showPage(0, read.size, null)
                    // It grew past what can be edited, and nobody is to lose what was typed before that.
                    if (draft != null) offer = Offer(draft, isOlder = true)
                }

                is ReadText.Whole -> {
                    val decoded = withContext(work) { TextCodec.decode(read.bytes) }
                    if (decoded == null) {
                        phase = Phase.Failed(unreadable)
                        return
                    }
                    val text = withContext(work) { FoldedText(decoded.text) }
                    // Typed while it was read anew: what is typed stays, and saving it asks about the file.
                    if (isDirty) return
                    onlyRead = if (mayWrite) null else OnlyRead.READ_ONLY
                    seen = read.seen
                    format = decoded.format
                    saved = decoded.text
                    isMissing = false
                    show(text)
                    phase = Phase.Whole
                    take(draft)
                }
            }
        } catch (error: Exception) {
            if (error is CancellationException) throw error
            val draft = if (error is FerryException.NotFound) drafts.find(locationId, path) else null
            if (draft == null) {
                phase = Phase.Failed(error.problem())
            } else {
                missing(draft)
            }
        }
        waiting?.let { one ->
            if (offer == null) {
                waiting = null
                edit(one)
            }
        }
    }

    /** The file is gone, and what was typed is all there is of it. */
    private suspend fun missing(draft: Draft) {
        onlyRead = null
        saved = ""
        seen = null
        format = draft.format
        show(withContext(work) { FoldedText(draft.text) })
        isMissing = true
        isDirty = true
        phase = Phase.Whole
        pen = pen ?: readers.firstOrNull()
    }

    private suspend fun take(draft: Draft?) {
        when {
            draft == null -> Unit
            draft.text == saved -> drafts.forget(locationId, path)
            draft.returns -> putBack(draft)
            else -> offer = Offer(draft, isOlder = draft.seen?.matches(seen ?: Seen()) != true)
        }
    }

    private suspend fun putBack(draft: Draft) {
        // A save is checked against the file the typing began from, and not the one that is there now.
        seen = draft.seen
        format = draft.format
        show(withContext(work) { FoldedText(draft.text) })
        isDirty = draft.text != saved
        pen = waiting ?: pen ?: readers.firstOrNull()
        waiting = null
    }

    /** Yes to the [offer]. */
    fun restore() {
        val offered = offer?.draft ?: return
        offer = null
        scope.launch {
            if (phase is Phase.Page) {
                // Beside the large file that took its place, when it is saved.
                saved = ""
                onlyRead = null
                phase = Phase.Whole
            }
            putBack(offered)
            keepNow()
        }
    }

    /** No to it. */
    fun refuse() {
        offer = null
        scope.launch { drafts.forget(locationId, path) }
        waiting?.let {
            waiting = null
            edit(it)
        }
    }

    private fun show(text: FoldedText) {
        content.removeContentListener(listener)
        comparing?.cancel()
        content = text
        isDirty = false
        changes++
        text.addContentListener(listener)
    }

    private fun changed() {
        changes++
        comparing?.cancel()
        if (content.plainLength != saved.length) {
            isDirty = true
        } else if (saved.length <= COMPARED_AT_ONCE) {
            isDirty = content.plain() != saved
        } else {
            isDirty = true
            comparing =
                scope.launch {
                    delay(DRAFT_AFTER_MS)
                    val shot = content.snapshot()
                    isDirty = withContext(work) { FoldedText.takeOut(shot) != saved }
                    if (!isDirty) drafts.forget(locationId, path)
                }
        }
        if (saving is Saving.Failed) saving = Saving.Idle
        keepSoon()
    }

    /** A moment after the last key, and while somebody types without a pause every few seconds. */
    private fun keepSoon() {
        val waited = if (drafting?.isActive == true) now() - draftedAt else 0
        if (drafting?.isActive != true) draftedAt = now()
        drafting?.cancel()
        drafting =
            scope.launch {
                delay(if (waited > DRAFT_AT_LATEST_MS) 0 else DRAFT_AFTER_MS)
                keep()
            }
    }

    private suspend fun keep(returns: Boolean = false) {
        if (isLockedOut && !returns) return
        // What is offered is not overwritten before the person has said what becomes of it.
        if (offer != null) return
        if (!isDirty) return drafts.forget(locationId, path)
        val shot = content.snapshot()
        val path = path
        val seen = seen
        val format = format
        val text = withContext(work) { FoldedText.takeOut(shot) }
        // A full disk is no reason to stop typing: the text is still here, and can be saved.
        quietly { drafts.keep(Draft(locationId, path, text, now(), seen, format, returns)) }
    }

    /** At once, when the text is left or Ferry is. */
    fun keepNow() {
        if (!isDirty || phase != Phase.Whole) return
        drafting?.cancel()
        drafting = scope.launch { keep() }
    }

    /** The vault locked: what was typed waits in memory and comes back by itself. */
    suspend fun lockOut() {
        loading?.cancel()
        drafting?.cancel()
        // First: the screen closes meanwhile, and would keep it once more as something to be asked about.
        isLockedOut = true
        if (isDirty) keep(returns = true)
    }

    fun save(mode: SaveMode = SaveMode.IF_UNCHANGED) {
        if (phase != Phase.Whole || saving == Saving.Running) return
        if (!isDirty && saving == Saving.Idle) return
        saving = Saving.Running
        scope.launch {
            saving =
                try {
                    write(mode)
                } catch (error: Exception) {
                    if (error is CancellationException) {
                        saving = Saving.Idle
                        throw error
                    }
                    Saving.Failed(error.problem())
                }
        }
    }

    private suspend fun write(mode: SaveMode): Saving {
        drafting?.cancel()
        val was = path
        val shot = content.snapshot()
        val text = withContext(work) { FoldedText.takeOut(shot) }
        val bytes = withContext(work) { TextCodec.encode(text, format) }
        // Kept before it is written: whatever ends Ferry now, the text is there.
        keep()
        val result = store.save(locationId, was, bytes, seen.takeUnless { isMissing }, mode)
        val item = result.item
        if (!result.saved) return if (item == null) Saving.Gone else Saving.Changed
        saved = text
        seen = result.version?.let(Seen::of) ?: store.look(locationId, item?.path ?: was)
        format = TextCodec.formatFor(text, format)
        isMissing = false
        if (result.asCopy && item != null) {
            drafts.forget(locationId, was)
            path = item.path
            savedAs = item.name
            onMoved(was, item.path)
        }
        saves++
        val isSame = content.plainLength == text.length && stillIs(text)
        isDirty = !isSame
        if (isSame) drafts.forget(locationId, path) else keepSoon()
        return Saving.Idle
    }

    private suspend fun stillIs(text: String): Boolean {
        val shot = content.snapshot()
        return withContext(work) { FoldedText.takeOut(shot) == text }
    }

    /** The file is not there any more: it is written anew, and what came there meanwhile is asked about. */
    fun saveAgain() {
        isMissing = true
        saving = Saving.Idle
        save()
    }

    /** Closes the question after a save that was refused. The text stays as it is. */
    fun answered() {
        if (saving != Saving.Running) saving = Saving.Idle
    }

    fun readSavedAs() {
        savedAs = null
    }

    /** What is in the file, in the place of what was typed. */
    fun discardAndReload() {
        saving = Saving.Idle
        isDirty = false
        pen = null
        drafting?.cancel()
        scope.launch {
            drafts.forget(locationId, path)
            load()
        }
    }

    /** Gives up what was typed, when the file is closed. */
    fun discard() {
        drafting?.cancel()
        comparing?.cancel()
        isDirty = false
        scope.launch { drafts.forget(locationId, path) }
    }

    /** Back to what was saved last. It can be undone like anything that is typed. */
    fun revert() = replaceWhole(saved)

    fun replaceWhole(text: String) {
        val last = content.lineCount - 1
        content.replace(0, 0, last, content.getColumnCount(last), text)
    }

    /** Shows what the file is now, when it was changed elsewhere and nothing was typed here. */
    fun refresh() {
        if (phase == Phase.Loading || isDirty || pen != null || saving != Saving.Idle || offer != null) return
        if (loading?.isActive == true) return
        loading =
            scope.launch {
                val at = store.look(locationId, path) ?: return@launch
                val before = seen
                if (before != null && !before.matches(at) && !isDirty && pen == null) read()
            }
    }

    fun turnTo(page: Int) {
        val at = phase as? Phase.Page ?: return
        if (page !in 0 until at.count) return
        loading?.cancel()
        loading =
            scope.launch {
                try {
                    showPage(page, at.size, at.encoding)
                } catch (error: Exception) {
                    if (error is CancellationException) throw error
                    phase = Phase.Failed(error.problem())
                }
            }
    }

    private suspend fun showPage(
        page: Int,
        size: Long,
        known: Encoding?,
    ) {
        val bytes = store.page(locationId, path, page, size)
        val encoding = known ?: withContext(work) { TextPages.encodingOf(bytes) }
        if (encoding == null) {
            phase = Phase.Failed(unreadable)
            return
        }
        show(withContext(work) { FoldedText(TextPages.text(page, size, bytes, encoding)) })
        phase = Phase.Page(page, TextPages.count(size), size, encoding)
    }

    private companion object {
        const val DRAFT_AFTER_MS = 1_200L
        const val DRAFT_AT_LATEST_MS = 10_000L
        const val COMPARED_AT_ONCE = 32_768
    }
}
