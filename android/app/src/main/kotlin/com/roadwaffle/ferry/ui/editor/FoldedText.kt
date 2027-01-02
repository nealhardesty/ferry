package com.roadwaffle.ferry.ui.editor

import io.github.rosemoe.sora.text.CharPosition
import io.github.rosemoe.sora.text.Content
import io.github.rosemoe.sora.text.LineSeparator

/**
 * The text that is edited. The editor lays out a whole line at a time, and a file that is one line of megabytes
 * would take it minutes. So a line far longer than any screen stands here in pieces, with [FOLD] between them: a
 * carriage return, which no text has inside Ferry, since every line ends with a line feed here. Whoever takes the
 * text out takes it out [plain], and the file never sees a fold.
 *
 * It can be read on another thread than the one it is changed on.
 */
internal class FoldedText(
    text: String,
) : Content(fold(text), true) {
    /** How many folds there are. */
    @Volatile
    var folds = 0
        private set

    /** The constructor above this one fills in the text through [insert], before anything here is set. */
    private val ready: Boolean

    init {
        for (line in 0 until lineCount) if (isFolded(line)) folds++
        ready = true
    }

    /** Whether the line goes on in the next: Ferry cut it there, and the file does not. */
    fun isFolded(line: Int): Boolean = getLine(line).lineSeparator == LineSeparator.CR

    /** Whether this line begins in the middle of one of the file's. */
    fun isContinued(line: Int): Boolean = line > 0 && folds > 0 && isFolded(line - 1)

    val plainLength: Int get() = length - folds

    /** The text as the file has it. */
    fun plain(): String = plain(this)

    /** The text as it is now, to be taken out on another thread: making one string of it takes a while. */
    fun snapshot(): Content = copyTextShallow()

    /** The lines that end with a fold, looked up once after every change. */
    private var foldedLines: IntArray? = null

    private fun foldedLines(): IntArray =
        foldedLines ?: (if (folds == 0) IntArray(0) else (0 until lineCount).filter(::isFolded).toIntArray())
            .also { foldedLines = it }

    private fun foldsBefore(line: Int): Int = foldedLines().binarySearch(line).let { if (it >= 0) it else -it - 1 }

    /** The number a line has in the file, from 1. */
    fun numberOf(line: Int): Int = line + 1 - foldsBefore(line)

    /** The line that has a number in the file: all of its pieces. */
    fun linesOf(number: Int): IntRange {
        var low = 0
        var high = lineCount - 1
        while (low < high) {
            val middle = (low + high) / 2
            if (numberOf(middle) < number) low = middle + 1 else high = middle
        }
        var last = low
        while (last < lineCount - 1 && isFolded(last)) last++
        return low..last
    }

    val numbers: Int get() = lineCount - folds

    /** The place in the file of a place in here. */
    fun plainIndex(
        line: Int,
        column: Int,
    ): Int = getCharIndex(line, column) - foldsBefore(line)

    /** And back: where a fold stands, the start of the next piece. */
    fun position(plain: Int): CharPosition {
        val lines = foldedLines()
        var low = 0
        var high = lines.size
        while (low < high) {
            val middle = (low + high) / 2
            // The fold itself is the character after the piece it ends.
            val at = getCharIndex(lines[middle], end(lines[middle])) - middle
            if (at <= plain) low = middle + 1 else high = middle
        }
        return indexer.getCharPosition((plain + low).coerceIn(0, length)).fromThis()
    }

    /** Reads several lines as they are at one moment. */
    fun <T> reading(block: () -> T): T {
        lock(false)
        try {
            return block()
        } finally {
            unlock(false)
        }
    }

    private fun end(line: Int) = getColumnCount(line)

    private inline fun together(change: () -> Unit) {
        beginBatchEdit()
        try {
            change()
        } finally {
            endBatchEdit()
        }
    }

    /** What undoes and redoes writes back exactly what was there, folds included. */
    private val asItIs get() = !ready || isUndoManagerWorking

    override fun insert(
        line: Int,
        column: Int,
        text: CharSequence,
    ) {
        if (asItIs) return insertCounted(line, column, text)
        val clean = text.toString().withLineFeeds()
        val isCut = clean.length + end(line) > LONGEST
        when {
            // A fold and a line feed side by side would be read as one line ending.
            column == 0 && clean.startsWith('\n') && isContinued(line) -> {
                together {
                    val at = end(line - 1)
                    deleteCounted(line - 1, at, line, 0)
                    insert(line - 1, at, clean)
                }
            }

            isCut -> {
                together {
                    val before = lineCount
                    insertCounted(line, column, fold(clean, column))
                    val last = line + lineCount - before
                    refold(last)
                    tidy(last)
                }
            }

            folds > 0 && clean.endsWith('\n') -> {
                together {
                    val before = lineCount
                    insertCounted(line, column, clean)
                    tidy(line + lineCount - before)
                }
            }

            else -> {
                insertCounted(line, column, clean)
            }
        }
    }

    override fun delete(
        start: Int,
        end: Int,
    ) {
        val from = indexer.getCharPosition(start).fromThis()
        val to = indexer.getCharPosition(end)
        delete(from.line, from.column, to.line, to.column)
    }

    override fun delete(
        startLine: Int,
        columnOnStartLine: Int,
        endLine: Int,
        columnOnEndLine: Int,
    ) {
        if (asItIs) return deleteCounted(startLine, columnOnStartLine, endLine, columnOnEndLine)
        val length = columnOnStartLine + end(endLine) - columnOnEndLine
        if (folds == 0 && length <= LONGEST) {
            // Half a character is not a character: what is saved would have a question mark there.
            return deleteCounted(
                startLine,
                columnOnStartLine - if (isInCharacter(startLine, columnOnStartLine)) 1 else 0,
                endLine,
                columnOnEndLine + if (isInCharacter(endLine, columnOnEndLine)) 1 else 0,
            )
        }
        // Somebody who deletes sees no fold: it is the letter beside it that goes.
        val isOnlyFold =
            endLine == startLine + 1 && columnOnEndLine == 0 && columnOnStartLine == end(startLine) &&
                isFolded(startLine)
        val isForward = isOnlyFold && cursor.left().let { it.line == startLine && it.column == columnOnStartLine }
        val from = if (isOnlyFold && !isForward) columnOnStartLine - letterBefore(startLine) else columnOnStartLine
        val to = if (isForward) letterAfter(endLine) else columnOnEndLine
        together {
            deleteCounted(startLine, from, endLine, to)
            refold(startLine)
            tidy(startLine)
        }
    }

    private fun isInCharacter(
        line: Int,
        column: Int,
    ): Boolean {
        if (column !in 1 until end(line)) return false
        val words = getLine(line)
        return words[column].isLowSurrogate() && words[column - 1].isHighSurrogate()
    }

    private fun letterBefore(line: Int): Int {
        val end = end(line)
        return if (end > 1 && getLine(line)[end - 1].isLowSurrogate()) 2 else minOf(end, 1)
    }

    private fun letterAfter(line: Int): Int =
        if (end(line) > 1 && getLine(line)[0].isHighSurrogate()) 2 else minOf(end(line), 1)

    override fun replace(
        startLine: Int,
        columnOnStartLine: Int,
        endLine: Int,
        columnOnEndLine: Int,
        text: CharSequence,
    ) {
        if (!asItIs && startLine == endLine && columnOnStartLine == columnOnEndLine) {
            // Sora would take the last deletion for a part of this one, and Undo would bring that back as well.
            return if (text.isEmpty()) Unit else insert(startLine, columnOnStartLine, text)
        }
        val isPlain = folds == 0 && text.length + end(startLine) + end(endLine) <= LONGEST && !text.contains('\r')
        if (asItIs || isPlain) {
            return super.replace(startLine, columnOnStartLine, endLine, columnOnEndLine, text)
        }
        together {
            deleteCounted(startLine, columnOnStartLine, endLine, columnOnEndLine)
            if (text.isNotEmpty()) insert(startLine, columnOnStartLine, text)
            refold(startLine)
            tidy(startLine)
        }
    }

    /** An empty piece is no piece, and a fold beside a line feed would be read as one line ending with it. */
    private fun tidy(line: Int) {
        if (folds == 0 || end(line) > 0) return
        if (isFolded(line)) {
            deleteCounted(line, 0, line + 1, 0)
        } else if (isContinued(line)) {
            deleteCounted(line - 1, end(line - 1), line, 0)
        }
    }

    /** A line that has grown too long is cut in two. */
    private fun refold(line: Int) {
        var at = line
        while (end(at) > LONGEST) {
            val piece = getLineString(at)
            insertCounted(at, cut(piece, 0, 0), FOLD.toString())
            at++
        }
    }

    private fun insertCounted(
        line: Int,
        column: Int,
        text: CharSequence,
    ) {
        // Counted first: who listens to the change asks at once how long the text is.
        if (ready) folds += text.count { it == FOLD }
        foldedLines = null
        super.insert(line, column, text)
    }

    private fun deleteCounted(
        startLine: Int,
        columnOnStartLine: Int,
        endLine: Int,
        columnOnEndLine: Int,
    ) {
        if (folds > 0) folds -= (startLine until endLine).count(::isFolded)
        foldedLines = null
        super.delete(startLine, columnOnStartLine, endLine, columnOnEndLine)
    }

    companion object {
        const val FOLD = '\r'

        /** How long a piece is. */
        const val PIECE = 2000

        /** A line no longer than this is left whole. */
        const val LONGEST = 2 * PIECE

        /** How far back a better place to cut is looked for. */
        private const val LOOKED_BACK = 80

        /** The text of a [snapshot], which is done with then. */
        fun takeOut(snapshot: Content): String = plain(snapshot).also { snapshot.release() }

        fun plain(text: Content): String {
            val whole = StringBuilder(text.length)
            text.appendToStringBuilder(whole)
            val all = whole.toString()
            return if (all.indexOf(FOLD) < 0) all else all.replace(FOLD.toString(), "")
        }

        /** Cuts the lines of a text that are too long. [column] is where its first line begins. */
        fun fold(
            text: String,
            column: Int = 0,
        ): String {
            var out: StringBuilder? = null
            var copied = 0
            var start = 0
            var before = column
            while (start <= text.length) {
                val end = text.indexOf('\n', start).let { if (it < 0) text.length else it }
                if (end - start + before > LONGEST) {
                    val made = out ?: StringBuilder(text.length + text.length / PIECE + 1).also { out = it }
                    var at = start
                    while (end - at + before > LONGEST) {
                        val cut = cut(text, at, before)
                        made.append(text, copied, cut).append(FOLD)
                        copied = cut
                        at = cut
                        before = 0
                    }
                }
                before = 0
                start = end + 1
            }
            return out?.append(text, copied, text.length)?.toString() ?: text
        }

        /** Where the piece that begins at [from] ends: after a word or a sign where there is one, and in no character. */
        private fun cut(
            text: String,
            from: Int,
            before: Int,
        ): Int {
            val most = from + maxOf(PIECE - before, 1)
            for (at in most downTo maxOf(from + 1, most - LOOKED_BACK)) {
                val last = text[at - 1]
                if (!last.isLetterOrDigit() && !last.isSurrogate() && !text[at].isJoined()) return at
            }
            return if (text[most].isLowSurrogate()) most + 1 else most
        }

        /** What belongs to the letter before it. */
        private fun Char.isJoined() =
            isLowSurrogate() || this == '\u200d' || this in '\ufe00'..'\ufe0f' ||
                Character.getType(this) == Character.NON_SPACING_MARK.toInt()
    }
}
