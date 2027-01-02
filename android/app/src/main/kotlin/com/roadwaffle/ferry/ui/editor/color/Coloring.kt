package com.roadwaffle.ferry.ui.editor.color

import android.os.Bundle
import android.os.SystemClock
import com.roadwaffle.ferry.ui.editor.BracketMatch
import com.roadwaffle.ferry.ui.editor.FoldedText
import io.github.rosemoe.sora.lang.EmptyLanguage
import io.github.rosemoe.sora.lang.analysis.AnalyzeManager
import io.github.rosemoe.sora.lang.analysis.SequenceUpdateRange
import io.github.rosemoe.sora.lang.analysis.StyleReceiver
import io.github.rosemoe.sora.lang.brackets.BracketsProvider
import io.github.rosemoe.sora.lang.brackets.PairedBracket
import io.github.rosemoe.sora.lang.styling.Span
import io.github.rosemoe.sora.lang.styling.SpanFactory
import io.github.rosemoe.sora.lang.styling.Spans
import io.github.rosemoe.sora.lang.styling.Styles
import io.github.rosemoe.sora.lang.styling.TextStyle
import io.github.rosemoe.sora.text.CharPosition
import io.github.rosemoe.sora.text.Content
import io.github.rosemoe.sora.text.ContentReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch

/** Ferry's own lexers, in the form the editor asks for. Typing never waits for them. */
internal class Coloring(
    language: Language,
) : EmptyLanguage() {
    private val manager = Painter(language.lexer)

    override fun getAnalyzeManager(): AnalyzeManager = manager
}

/** The color numbers of the inks in the editor's scheme, after its own. */
internal fun Ink.colorId(): Int = FIRST_INK + ordinal

private const val FIRST_INK = 300

private val STYLES =
    Ink.entries
        .map { ink ->
            val bold = ink == Ink.KEYWORD || ink == Ink.HEADING || ink == Ink.STRONG
            val italic = ink == Ink.COMMENT || ink == Ink.EMPHASIS
            TextStyle.makeStyle(ink.colorId(), 0, bold, italic, false)
        }.toLongArray()

private class Painter(
    private val lexer: Lexer?,
) : AnalyzeManager {
    private val table = ColorTable()
    private val styles = Styles(TableSpans(table), false)
    private val changed = Channel<Unit>(Channel.CONFLATED)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile private var receiver: StyleReceiver? = null

    @Volatile private var text: FoldedText? = null

    /** Something before the line that is being read is no longer as it was. */
    @Volatile private var again = false

    init {
        if (lexer != null) scope.launch { for (one in changed) paint(lexer) }
    }

    override fun setReceiver(receiver: StyleReceiver?) {
        this.receiver = receiver
    }

    override fun reset(
        content: ContentReference,
        extraArguments: Bundle,
    ) {
        text = content.reference as? FoldedText
        table.reset(content.lineCount)
        again = true
        receiver?.updateBracketProvider(this, Brackets)
        changed.trySend(Unit)
    }

    // Both are called while the text is locked for the change, so the table never says anything of another text.
    override fun insert(
        start: CharPosition,
        end: CharPosition,
        insertedContent: CharSequence,
    ) {
        table.inserted(start.line, start.column, end.line, end.column)
        again = true
        changed.trySend(Unit)
    }

    override fun delete(
        start: CharPosition,
        end: CharPosition,
        deletedContent: CharSequence,
    ) {
        table.deleted(start.line, start.column, end.line, end.column)
        again = true
        changed.trySend(Unit)
    }

    override fun rerun() {
        changed.trySend(Unit)
    }

    override fun destroy() {
        scope.cancel()
        receiver = null
        text = null
    }

    private suspend fun paint(lexer: Lexer) {
        val inks = Inks()
        var line = 0
        var state = LineState()
        var first = Int.MAX_VALUE
        var last = -1
        var told = SystemClock.uptimeMillis()
        while (true) {
            currentCoroutineContext().ensureActive()
            val text = text ?: return
            // A few lines at a time: a key that is pressed meanwhile waits for no more than those.
            val isDone =
                text.reading {
                    if (again) {
                        again = false
                        line = 0
                        state = LineState()
                    }
                    val wrong = table.firstWrong(line, state) ?: return@reading true
                    line = wrong.first
                    state = wrong.second
                    var read = 0
                    first = minOf(first, line)
                    while (line < text.lineCount && read < AT_ONCE) {
                        val words = text.getLine(line)
                        // A line without end is no code anybody reads. What was open stays open.
                        val colors =
                            if (text.isFolded(line) || text.isContinued(line)) {
                                LineColors.plain(state)
                            } else {
                                inks.clear()
                                LineColors.of(state, lexer.line(words, state, inks), inks)
                            }
                        table.put(line, colors)
                        state = colors.end
                        read += words.length + 1
                        line++
                        // The next one may be right already.
                        if (table.line(line)?.begin == state) break
                    }
                    last = maxOf(last, line - 1)
                    false
                }
            val now = SystemClock.uptimeMillis()
            if (last >= 0 && (isDone || now - told > SHOWN_EVERY_MS)) {
                receiver?.updateStyles(this, styles, SequenceUpdateRange(first, last))
                told = now
                first = Int.MAX_VALUE
                last = -1
            }
            if (isDone) return
        }
    }

    private companion object {
        /** So many characters take well under a thousandth of a second. */
        const val AT_ONCE = 4096
        const val SHOWN_EVERY_MS = 100L
    }
}

/** The table as the editor reads it while it draws. */
private class TableSpans(
    private val table: ColorTable,
) : Spans {
    // The table follows the text itself.
    override fun adjustOnInsert(
        start: CharPosition,
        end: CharPosition,
    ) = Unit

    override fun adjustOnDelete(
        start: CharPosition,
        end: CharPosition,
    ) = Unit

    override fun getLineCount() = table.size

    override fun supportsModify() = false

    override fun modify(): Spans.Modifier = throw UnsupportedOperationException()

    override fun read(): Spans.Reader =
        object : Spans.Reader {
            private var spans = PLAIN

            override fun moveToLine(line: Int) {
                spans = getSpansOnLine(line)
            }

            override fun getSpanCount() = spans.size

            override fun getSpanAt(index: Int) = spans[index]

            override fun getSpansOnLine(line: Int): List<Span> {
                val colors = (if (line < 0) null else table.line(line)) ?: return PLAIN
                if (colors.size == 0) return PLAIN
                val first = colors.start(0)
                return buildList(colors.size + 1) {
                    if (first > 0) add(span(0, Ink.TEXT))
                    for (index in 0 until colors.size) add(span(colors.start(index), colors.ink(index)))
                }
            }
        }

    private companion object {
        fun span(
            column: Int,
            ink: Ink,
        ): Span = SpanFactory.obtainNoExt(column, STYLES[ink.ordinal])

        val PLAIN = listOf(span(0, Ink.TEXT))
    }
}

private object Brackets : BracketsProvider {
    override fun getPairedBracketAt(
        text: Content,
        index: Int,
    ): PairedBracket? {
        val near = (index - 1..index).any { it in text.indices && text[it] in "()[]{}" }
        if (!near) return null
        // As a string at once: asked for one by one, each character would be looked up in its line.
        val from = maxOf(0, index - BracketMatch.REACH - 1)
        val around = text.substring(from, minOf(text.length, index + BracketMatch.REACH + 1))
        val (left, right) = BracketMatch.at(around, index - from) ?: return null
        return PairedBracket(from + left, from + right)
    }
}
