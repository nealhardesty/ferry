package com.roadwaffle.ferry.ui.editor

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.Context
import android.graphics.Canvas
import android.graphics.Rect
import android.graphics.Typeface
import android.os.Bundle
import android.os.PersistableBundle
import android.text.InputType
import android.view.ActionMode
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import com.roadwaffle.ferry.ui.editor.color.Coloring
import com.roadwaffle.ferry.ui.editor.color.Language
import io.github.rosemoe.sora.event.ContentChangeEvent
import io.github.rosemoe.sora.event.HandleStateChangeEvent
import io.github.rosemoe.sora.event.LongPressEvent
import io.github.rosemoe.sora.event.ScrollEvent
import io.github.rosemoe.sora.event.SelectionChangeEvent
import io.github.rosemoe.sora.util.IntPair
import io.github.rosemoe.sora.util.LongArrayList
import io.github.rosemoe.sora.widget.CodeEditor
import io.github.rosemoe.sora.widget.EditorRenderer
import io.github.rosemoe.sora.widget.SelectionMovement
import io.github.rosemoe.sora.widget.component.EditorAutoCompletion
import io.github.rosemoe.sora.widget.component.EditorDiagnosticTooltipWindow
import io.github.rosemoe.sora.widget.component.EditorTextActionWindow
import io.github.rosemoe.sora.widget.component.Magnifier

/**
 * Where a text is read and typed. The drawing, the layout and the keyboard's side of it are Sora Editor's; what a
 * key does, what is found, and what other apps and the keyboard may know of the text are Ferry's (SPEC §22.2).
 */
@SuppressLint("ViewConstructor") // Made by Ferry alone, never from a layout file.
internal class EditorView(
    context: Context,
    /** The text is from a vault: no keyboard learns from it, and no clipboard shows it. */
    private val isSecret: Boolean,
    private val onKey: (Int, KeyEvent) -> Boolean,
) : CodeEditor(context) {
    /** What was looked for last, in places of the file. */
    var matches: Matches? = null
        set(value) {
            if (field === value) return
            field = value
            renderContext.invalidateRenderNodes()
            invalidate()
        }

    /** Something typed, deleted, undone or selected. */
    var onMoved: () -> Unit = {}

    private var actions: ActionMode? = null
    private var isPasting = false
    private val accessibility = context.getSystemService(AccessibilityManager::class.java)

    private val folded: FoldedText get() = text as FoldedText

    init {
        props.apply {
            symbolPairAutoCompletion = false
            autoIndent = false
            deleteEmptyLineFast = false
            autoCompletionOnComposing = false
            drawSideBlockLine = false
            stickyScroll = false
            boldMatchingDelimiters = false
            mouseContextMenu = false
            formatPastedText = false
            enableRoundTextBackground = true
            maxAccessibilityTextLength = READ_ALOUD
            clipboardTextLengthLimit = CLIPBOARD_MOST
        }
        // Their windows are Sora's own; Ferry has the system's.
        getComponent(EditorAutoCompletion::class.java).isEnabled = false
        getComponent(EditorTextActionWindow::class.java).isEnabled = false
        getComponent(EditorDiagnosticTooltipWindow::class.java).isEnabled = false
        getComponent(Magnifier::class.java).isEnabled = true
        typefaceText = Typeface.MONOSPACE
        typefaceLineNumber = Typeface.MONOSPACE
        isScalable = false
        isBlockLineEnabled = false
        isHighlightCurrentBlock = false
        isDisplayLnPanel = false
        isCursorAnimationEnabled = false
        isStickyTextSelection = false
        isDisableSoftKbdIfHardKbdAvailable = false
        setLineSpacing(0f, LINE_SPACING)
        isSaveEnabled = false
        importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        subscribeAlways(ContentChangeEvent::class.java, ::hearChange)
        subscribeAlways(SelectionChangeEvent::class.java, ::hearSelection)
        subscribeAlways(ScrollEvent::class.java) { actions?.invalidateContentRect() }
        subscribeAlways(HandleStateChangeEvent::class.java) { event ->
            // While a handle is moved its menu would be in the way.
            if (event.isHeld) actions?.hide(ActionMode.DEFAULT_HIDE_DURATION.toLong()) else actions?.hide(0)
        }
        subscribeAlways(LongPressEvent::class.java) { post { if (!cursor.isSelected) showActions() } }
    }

    override fun onCreateRenderer(): EditorRenderer = FoldedRenderer(this)

    /** Shows a text, at the place where it was last read. */
    fun show(
        text: FoldedText,
        language: Language,
        isSameFile: Boolean,
    ) {
        if (this.text === text) return
        val line = firstVisibleLine
        val left = cursor.left().fromThis()
        // Typing is checked on the layout that is there, so one text is taken away before the next one comes.
        setText(text, true, null)
        if (!isSameFile || this.editorLanguage !is Coloring) setEditorLanguage(Coloring(language))
        if (!isSameFile) return
        val at = left.line.coerceAtMost(text.lineCount - 1)
        setSelection(at, left.column.coerceAtMost(text.getColumnCount(at)), false)
        post { jumpTo(line) }
    }

    /** Where a view begins that takes the place of another. */
    fun keep(top: Int) {
        if (top > 0) post { jumpTo(top) }
    }

    /** What was said, where [isEditable] also says no for as long as the lines are laid out. */
    var mayType = true
        set(may) {
            if (field == may) return
            field = may
            isEditable = may
        }

    private var isAsking = false

    /**
     * With the keyboard. It is asked for a moment long: a dialog that is closing still has the window, a view just
     * made can take no focus before it has its place nor be typed in before its lines are laid out, and the keyboard
     * that is there can go with the dialog.
     * [onDone] is not called by a view that is taken away before, and the next one asks.
     */
    fun beginTyping(onDone: () -> Unit) {
        if (isAsking) return
        isAsking = true
        post { askForKeyboard(KEYBOARD_ASKED, KEYBOARD_WAITS, onDone) }
    }

    private fun askForKeyboard(
        times: Int,
        waits: Int,
        onDone: () -> Unit,
    ) {
        val isHere = hasWindowFocus() && isEditable && (isFocused || (times == KEYBOARD_ASKED && requestFocus()))
        if (isHere) showSoftInput()
        val left = if (isHere) times - 1 else times
        // Once the focus was here and went on, it is left alone.
        val wentOn = times < KEYBOARD_ASKED && hasWindowFocus() && !isFocused
        val isOver = left == 0 || waits == 0 || !mayType || wentOn
        if (!isOver && isAttachedToWindow) {
            postDelayed({ askForKeyboard(left, waits - 1, onDone) }, KEYBOARD_AFTER_MS)
            return
        }
        isAsking = false
        if (isOver) onDone()
    }

    private val cursorInView = Runnable { if (isFocused && mayType) ensureSelectionVisible() }

    /** The keyboard comes up over the line that was tapped. Sora's scrolling is overtaken by its next step. */
    override fun onSizeChanged(
        w: Int,
        h: Int,
        oldWidth: Int,
        oldHeight: Int,
    ) {
        super.onSizeChanged(w, h, oldWidth, oldHeight)
        if (h >= oldHeight) return
        removeCallbacks(cursorInView)
        postDelayed(cursorInView, SETTLED_MS)
    }

    private var letters = 0f to 0f

    /** As large as the person has text, however large the screen is told to show everything. */
    fun setLetters(
        density: Float,
        scale: Float,
    ) {
        if (letters == density to scale) return
        letters = density to scale
        setTextSize(LETTERS)
        setDividerMargin(MARGIN * density)
        lineNumberMarginLeft = MARGIN * density
    }

    /** Puts a line at the top, without moving the cursor. */
    fun jumpTo(line: Int) {
        val to = layout.getCharLayoutOffset(line.coerceIn(0, lineCount - 1), 0)[0] - rowHeight
        scroller.startScroll(offsetX, offsetY, 0, to.toInt().coerceIn(0, scrollMaxY) - offsetY, 0)
        scroller.abortAnimation()
        invalidate()
    }

    // Typing

    private fun before(): Char? =
        cursor.left().let {
            if (it.column >
                0
            ) {
                text.getLine(it.line)[it.column - 1]
            } else {
                null
            }
        }

    private fun after(): Char? =
        cursor.right().let { if (it.column < text.getColumnCount(it.line)) text.getLine(it.line)[it.column] else null }

    override fun commitText(
        text: CharSequence,
        applyAutoIndent: Boolean,
        applySymbolCompletion: Boolean,
    ) {
        val content = this.text
        val cursor = cursor
        if (isPasting || !applyAutoIndent || text.length != 1) return super.commitText(text, false, false)
        if (text[0] == '\n') {
            val left = cursor.left()
            val line = content.getLine(left.line).subSequence(0, left.column)
            val new = Typing.newLine(line, after())
            super.commitText(new.text, false, false)
            if (new.back >
                0
            ) {
                content.indexer.getCharPosition(cursor.left - new.back).let { setSelection(it.line, it.column) }
            }
            return
        }
        when (val key = Typing.key(text, before(), after(), cursor.isSelected)) {
            Typing.Key.Plain -> {
                super.commitText(text, false, false)
            }

            Typing.Key.StepOver -> {
                setSelection(cursor.leftLine, cursor.leftColumn + 1)
            }

            is Typing.Key.Pair -> {
                val from = cursor.left().fromThis()
                val to = cursor.right().fromThis()
                if (!cursor.isSelected) {
                    content.insert(from.line, from.column, key.open + key.close)
                    return setSelection(from.line, from.column + 1)
                }
                content.beginBatchEdit()
                content.insert(to.line, to.column, key.close)
                content.insert(from.line, from.column, key.open)
                content.endBatchEdit()
                val moved = if (to.line == from.line) 1 else 0
                setSelectionRegion(from.line, from.column + 1, to.line, to.column + moved)
            }
        }
    }

    override fun deleteText() {
        val at = cursor.left()
        if (!cursor.isSelected && Typing.isEmptyPair(before(), after())) {
            text.delete(at.line, at.column - 1, at.line, at.column + 1)
        } else {
            super.deleteText()
        }
    }

    override fun pasteText(text: CharSequence?) {
        isPasting = true
        try {
            super.pasteText(text)
        } finally {
            isPasting = false
        }
    }

    /** A key of Ferry's own row. What the keyboard is still writing is done with first. */
    fun press(text: String) {
        if (!isEditable) return
        if (hasComposingText()) restartInput()
        commitText(text, true, true)
        notifyIMEExternalCursorChange()
        ensureSelectionVisible()
    }

    override fun indentOrCommitTab() {
        if (cursor.isSelected && cursor.leftLine != cursor.rightLine) indent() else press("\t")
    }

    override fun unindentSelection() = outdent()

    fun indent() = eachLine { line -> text.insert(line, 0, Typing.step(text.getLine(line))) }

    fun outdent() =
        eachLine { line ->
            val goes = Typing.outdent(text.getLine(line))
            if (goes > 0) text.delete(line, 0, line, goes)
        }

    private fun eachLine(change: (Int) -> Unit) {
        if (!isEditable) return
        if (hasComposingText()) restartInput()
        // A selection that ends before the first letter of a line does not mean that line.
        val last = cursor.rightLine - if (cursor.isSelected && cursor.rightColumn == 0) 1 else 0
        text.beginBatchEdit()
        for (line in cursor.leftLine..maxOf(last, cursor.leftLine)) {
            if (!folded.isContinued(line)) change(line)
        }
        text.endBatchEdit()
        notifyIMEExternalCursorChange()
    }

    override fun undo() {
        if (hasComposingText()) restartInput()
        super.undo()
        ensureSelectionVisible()
    }

    override fun redo() {
        if (hasComposingText()) restartInput()
        super.redo()
        ensureSelectionVisible()
    }

    override fun onKeyDown(
        keyCode: Int,
        event: KeyEvent,
    ): Boolean {
        if (event.repeatCount == 0 && onKey(keyCode, event)) return true
        // Redo has two keys, as in other apps.
        val isRedo = event.hasModifiers(KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON)
        return when {
            keyCode == KeyEvent.KEYCODE_Z && isRedo -> {
                if (isEditable) redo()
                true
            }

            // What the window does with them: the next button, and the end of typing.
            keyCode == KeyEvent.KEYCODE_TAB && !isEditable -> {
                false
            }

            keyCode == KeyEvent.KEYCODE_ESCAPE && !cursor.isSelected -> {
                false
            }

            else -> {
                super.onKeyDown(keyCode, event)
            }
        }
    }

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        val connection = super.onCreateInputConnection(outAttrs) ?: return null
        outAttrs.inputType = if (mustCompose()) TYPED else TYPED or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_ACTION_NONE or if (isSecret) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0
        return Keyboard(connection)
    }

    /**
     * Gboard corrects and suggests although it is asked not to (2027-01-02), and stops only in a field for a password
     * that can be seen. There it has no Japanese or Chinese, so whoever has such a keyboard keeps the plain field.
     */
    private fun mustCompose(): Boolean {
        val keyboards = context.getSystemService(InputMethodManager::class.java)
        return keyboards.getEnabledInputMethodSubtypeList(null, true).any { Typing.isComposed(it.languageTag) }
    }

    private inner class Keyboard(
        connection: InputConnection,
    ) : InputConnectionWrapper(connection, false) {
        /** Sora sends Enter round by the window, and the next letter can come before it. */
        override fun commitText(
            text: CharSequence?,
            newCursorPosition: Int,
        ): Boolean {
            if (text?.toString() != "\n" || !isEditable) return super.commitText(text, newCursorPosition)
            finishComposingText()
            press("\n")
            return true
        }
    }

    private fun hearChange(event: ContentChangeEvent) {
        val isFold = event.action == ContentChangeEvent.ACTION_INSERT && event.changedText.contains(FoldedText.FOLD)
        // The line was cut while the keyboard writes a word: it is to ask anew where that word stands.
        if (isFold && hasComposingText()) post { restartInput() }
        actions?.finish()
        onMoved()
        if (accessibility.isEnabled) tell(event)
    }

    private fun hearSelection(event: SelectionChangeEvent) {
        onMoved()
        if (accessibility.isEnabled) tellSelection()
        when {
            !cursor.isSelected -> actions?.finish()
            event.cause == SelectionChangeEvent.CAUSE_TEXT_MODIFICATION -> Unit
            event.cause == SelectionChangeEvent.CAUSE_SEARCH -> Unit
            actions != null -> actions?.invalidateContentRect()
            else -> post { if (cursor.isSelected) showActions() }
        }
    }

    // What is found

    override fun computeMatchedPositions(
        line: Int,
        positions: LongArrayList,
    ) {
        positions.clear()
        val found = matches ?: return
        val start = folded.plainIndex(line, 0)
        val end = start + text.getColumnCount(line)
        var index = found.after(start - found.length + 1)
        while (index < found.size && found.start(index) < end) {
            val from = maxOf(found.start(index), start) - start
            val to = minOf(found.start(index) + found.length, end) - start
            if (from < to) positions.add(IntPair.pack(from, to))
            index++
        }
    }

    /** Selects a piece of the file and brings it into view. */
    fun select(
        start: Int,
        end: Int,
    ) {
        val from = folded.position(start)
        val to = folded.position(end)
        // Sora takes the focus with every selection. Here it is in the field where the words are written.
        leavesFocus = true
        setSelectionRegion(from.line, from.column, to.line, to.column, true, SelectionChangeEvent.CAUSE_SEARCH)
        leavesFocus = false
    }

    private var leavesFocus = false

    override fun requestFocus(
        direction: Int,
        previouslyFocusedRect: Rect?,
    ): Boolean = !leavesFocus && super.requestFocus(direction, previouslyFocusedRect)

    /** The place of the selection in the file. */
    val selected: IntRange
        get() {
            val from = folded.plainIndex(cursor.leftLine, cursor.leftColumn)
            return from until folded.plainIndex(cursor.rightLine, cursor.rightColumn)
        }

    /** Puts words in the place of what is selected, as they are. */
    fun put(words: String) {
        if (!isEditable) return
        if (hasComposingText()) restartInput()
        super.commitText(words, false, false)
        notifyIMEExternalCursorChange()
    }

    /** For a change of the whole text, after which it still stands where it was read. */
    fun keepingPlace(change: () -> Unit) {
        if (hasComposingText()) restartInput()
        val top = firstVisibleLine
        val at = cursor.left().fromThis()
        change()
        val line = at.line.coerceAtMost(lineCount - 1)
        setSelection(line, at.column.coerceAtMost(text.getColumnCount(line)), false)
        jumpTo(top)
    }

    fun goTo(number: Int) {
        val lines = folded.linesOf(number)
        val last = lines.last
        setSelectionRegion(
            lines.first,
            0,
            last,
            text.getColumnCount(last),
            true,
            SelectionChangeEvent.CAUSE_SEARCH,
        )
        post { jumpTo((lines.first - LINES_ABOVE).coerceAtLeast(0)) }
    }

    // What is copied

    override fun copyText(shouldCopyLine: Boolean) {
        // With nothing selected there is nothing to copy: the line would surprise on a phone.
        if (cursor.isSelected || !isInTouchMode) super.copyText(shouldCopyLine)
    }

    override fun copyTextToClipboard(
        text: CharSequence,
        start: Int,
        end: Int,
    ) {
        if (end <= start) return
        val words = (if (text === this.text) this.text.substring(start, end) else text.substring(start, end))
        val clip = ClipData.newPlainText("", words.replace(FoldedText.FOLD.toString(), ""))
        if (isSecret) {
            // Neither shown where it is copied nor kept by a clipboard that remembers.
            clip.description.extras =
                PersistableBundle().apply { putBoolean(IS_SENSITIVE, true) }
        }
        try {
            clipboardManager.setPrimaryClip(clip)
        } catch (_: RuntimeException) {
            onTooMuch()
        }
    }

    /** More was selected than an app can hand to another. */
    var onTooMuch: () -> Unit = {}

    private fun showActions() {
        if (actions != null || !isAttachedToWindow || !hasWindowFocus()) return
        actions = startActionMode(Actions(), ActionMode.TYPE_FLOATING)
    }

    private inner class Actions : ActionMode.Callback2() {
        override fun onCreateActionMode(
            mode: ActionMode,
            menu: Menu,
        ): Boolean {
            val words =
                buildList {
                    if (cursor.isSelected && isEditable) add(android.R.id.cut to android.R.string.cut)
                    if (cursor.isSelected) add(android.R.id.copy to android.R.string.copy)
                    if (isEditable &&
                        clipboardManager.hasPrimaryClip()
                    ) {
                        add(android.R.id.paste to android.R.string.paste)
                    }
                    add(android.R.id.selectAll to android.R.string.selectAll)
                }
            words.forEachIndexed { at, (id, text) -> menu.add(Menu.NONE, id, at, text) }
            return true
        }

        override fun onPrepareActionMode(
            mode: ActionMode,
            menu: Menu,
        ) = false

        override fun onActionItemClicked(
            mode: ActionMode,
            item: MenuItem,
        ): Boolean {
            when (item.itemId) {
                android.R.id.cut -> cutText()
                android.R.id.copy -> copyText()
                android.R.id.paste -> pasteText()
                android.R.id.selectAll -> selectAll()
            }
            if (item.itemId != android.R.id.selectAll) mode.finish()
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
            actions = null
        }

        override fun onGetContentRect(
            mode: ActionMode,
            view: View,
            outRect: Rect,
        ) {
            val top = getCharOffsetY(cursor.leftLine, cursor.leftColumn).toInt() - rowHeight
            val bottom = getCharOffsetY(cursor.rightLine, cursor.rightColumn).toInt()
            val isOneRow = bottom - top <= rowHeight
            val left = if (isOneRow) getCharOffsetX(cursor.leftLine, cursor.leftColumn).toInt() else 0
            val right = if (isOneRow) getCharOffsetX(cursor.rightLine, cursor.rightColumn).toInt() else width
            outRect.set(
                left.coerceIn(0, width),
                top.coerceIn(0, height),
                right.coerceIn(0, width),
                // Under the handles, where it stands when there is no room above.
                (bottom + rowHeight).coerceIn(0, height),
            )
        }
    }

    // What is read aloud

    override fun getAccessibilityClassName(): CharSequence = EditText::class.java.name

    override fun createAccessibilityNodeInfo(): AccessibilityNodeInfo? =
        super.createAccessibilityNodeInfo()?.apply {
            inputType = TYPED
            if (!isEditable) {
                removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CUT)
                removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE)
            }
            // A whole text is not put in the place of another unasked.
            removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
            addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_SELECTION)
            addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_NEXT_AT_MOVEMENT_GRANULARITY)
            addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY)
            movementGranularities = AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER or
                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD or AccessibilityNodeInfo.MOVEMENT_GRANULARITY_LINE
            isPassword = false
        }

    override fun performAccessibilityAction(
        action: Int,
        arguments: Bundle?,
    ): Boolean {
        when (action) {
            AccessibilityNodeInfo.ACTION_SET_TEXT -> {
                return false
            }

            AccessibilityNodeInfo.ACTION_CUT, AccessibilityNodeInfo.ACTION_PASTE -> {
                if (!isEditable) return false
            }

            AccessibilityNodeInfo.ACTION_CLICK -> {
                requestFocus()
                showSoftInput()
                return true
            }

            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, android.R.id.accessibilityActionScrollDown -> {
                return turn(1)
            }

            AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, android.R.id.accessibilityActionScrollUp -> {
                return turn(-1)
            }

            AccessibilityNodeInfo.ACTION_SET_SELECTION -> {
                val start = arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, -1) ?: -1
                val end = arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, -1) ?: -1
                if (start !in 0..text.length || end !in 0..text.length) return false
                val from = text.indexer.getCharPosition(minOf(start, end)).fromThis()
                val to = text.indexer.getCharPosition(maxOf(start, end)).fromThis()
                setSelectionRegion(from.line, from.column, to.line, to.column)
                return true
            }

            AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY,
            AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY,
            -> {
                return step(arguments, action == AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY)
            }
        }
        return super.performAccessibilityAction(action, arguments)
    }

    private fun turn(pages: Int): Boolean {
        val to = (offsetY + pages * (height - 2 * rowHeight)).coerceIn(0, scrollMaxY)
        if (to == offsetY) return false
        scroller.startScroll(offsetX, offsetY, 0, to - offsetY)
        invalidate()
        return true
    }

    /** A letter, a word or a line on, which is then read. */
    private fun step(
        arguments: Bundle?,
        isForward: Boolean,
    ): Boolean {
        val by = arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT) ?: return false
        val isExtending = arguments.getBoolean(AccessibilityNodeInfo.ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN)
        val movement =
            when (by) {
                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER -> {
                    if (isForward) SelectionMovement.RIGHT else SelectionMovement.LEFT
                }

                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD -> {
                    if (isForward) SelectionMovement.NEXT_WORD_BOUNDARY else SelectionMovement.PREVIOUS_WORD_BOUNDARY
                }

                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_LINE -> {
                    if (isForward) SelectionMovement.DOWN else SelectionMovement.UP
                }

                else -> {
                    return false
                }
            }
        val from = cursor.right
        moveOrExtendSelection(movement, isExtending)
        val to = cursor.right
        if (to == from) return false
        val isLine = by == AccessibilityNodeInfo.MOVEMENT_GRANULARITY_LINE
        val words =
            if (isLine) {
                text.getLineString(
                    cursor.rightLine,
                )
            } else {
                text.substring(minOf(from, to), maxOf(from, to))
            }
        sendAccessibilityEventUnchecked(
            event(AccessibilityEvent.TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY, words).apply {
                fromIndex = 0
                toIndex = words.length
                movementGranularity = by
                this.action =
                    if (isForward) {
                        AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY
                    } else {
                        AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY
                    }
            },
        )
        return true
    }

    private fun event(
        type: Int,
        words: CharSequence,
    ) = AccessibilityEvent(type).also {
        onInitializeAccessibilityEvent(it)
        it.className = accessibilityClassName
        it.text.add(words)
        it.itemCount = words.length
    }

    /** The line that was typed in is told, and not a text of megabytes with every key. */
    private fun tell(event: ContentChangeEvent) {
        if (event.action == ContentChangeEvent.ACTION_SET_NEW_TEXT) return
        val at = event.changeStart
        val line = text.getLineString(at.line)
        val isInsert = event.action == ContentChangeEvent.ACTION_INSERT
        val count = event.changedText.length.coerceAtMost(if (isInsert) line.length - at.column else READ_ALOUD)
        sendAccessibilityEventUnchecked(
            event(AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED, line).apply {
                fromIndex = at.column
                if (isInsert) {
                    addedCount = count
                    beforeText = line.removeRange(at.column, at.column + count)
                } else {
                    removedCount = count
                    beforeText = line.take(at.column) + event.changedText.take(count) + line.drop(at.column)
                }
            },
        )
    }

    private fun tellSelection() {
        val right = cursor.right()
        val line = text.getLineString(right.line)
        val left = if (cursor.leftLine == right.line) cursor.leftColumn else 0
        sendAccessibilityEventUnchecked(
            event(AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED, line).apply {
                fromIndex = left.coerceAtMost(line.length)
                toIndex = right.column.coerceAtMost(line.length)
            },
        )
    }

    override fun release() {
        actions?.finish()
        super.release()
    }

    companion object {
        const val READ_ALOUD = 20_000

        /** `ClipDescription.EXTRA_IS_SENSITIVE`, which Android 12's keyboards look for as well. */
        private const val IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"

        /** As much as one app can hand another at once, with room for the rest of the message. */
        private const val CLIPBOARD_MOST = 400 * 1024
        private const val LETTERS = 14f
        private const val KEYBOARD_ASKED = 4
        private const val KEYBOARD_WAITS = 40
        private const val SETTLED_MS = 120L
        private const val KEYBOARD_AFTER_MS = 250L
        private const val MARGIN = 6f
        private const val LINE_SPACING = 1.15f
        private const val LINES_ABOVE = 3
        private const val TYPED =
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
    }
}

/** Numbers the lines of the file: a piece of a line that Ferry cut has none. */
private class FoldedRenderer(
    private val view: CodeEditor,
) : EditorRenderer(view) {
    override fun drawLineNumber(
        canvas: Canvas,
        line: Int,
        row: Int,
        offsetX: Float,
        width: Float,
        color: Int,
    ) {
        val text = view.text as? FoldedText
        if (text == null || text.folds == 0) return super.drawLineNumber(canvas, line, row, offsetX, width, color)
        if (!text.isContinued(line)) super.drawLineNumber(canvas, text.numberOf(line) - 1, row, offsetX, width, color)
    }
}
