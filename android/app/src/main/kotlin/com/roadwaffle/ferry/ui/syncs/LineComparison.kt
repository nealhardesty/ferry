package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.ADDED
import com.roadwaffle.ferry.ui.common.LINE_TINT
import com.roadwaffle.ferry.ui.common.LineRow
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.REMOVED
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SideNames
import uniffi.ferry_ffi.CompareStatus
import uniffi.ferry_ffi.DiffLine
import uniffi.ferry_ffi.DiffLineKind
import uniffi.ferry_ffi.TextComparison

/** More lines round a change than a file that is compared can have: all of them are asked for, and folded here. */
internal const val WHOLE_FILE = 2_000_000u

/** Lines left open on each side of a change. */
private const val AROUND = 3

/** How far the comparison of two versions has got. */
internal sealed interface Compared {
    data object Working : Compared

    data class Failed(
        val problem: Problem,
    ) : Compared

    @Immutable
    data class Done(
        val status: CompareStatus,
        val lines: List<DiffLine>,
        val onlyFirst: Int,
        val onlyOther: Int,
        val onlyLineEndings: Boolean,
        /** The two are far apart, and were compared in blocks. */
        val coarse: Boolean,
    ) : Compared {
        constructor(found: TextComparison) : this(
            status = found.status,
            lines = found.hunks.flatMap { it.lines },
            onlyFirst = found.removed.toInt(),
            onlyOther = found.added.toInt(),
            onlyLineEndings = found.onlyLineEndings,
            coarse = found.coarse,
        )
    }
}

/** One row of the comparison: what each folder has there, or a run of lines that are the same, folded. */
internal sealed interface CompareRow {
    data class Lines(
        val first: DiffLine?,
        val other: DiffLine?,
    ) : CompareRow

    data class Fold(
        /** Where the run begins, which is what it is known by when it is opened. */
        val start: Int,
        val count: Int,
    ) : CompareRow
}

/**
 * The rows to draw. Every run of same lines is folded but for a few beside a change, unless it was opened. With two
 * columns the lines that took each other's place stand side by side.
 */
internal fun compareRows(
    lines: List<DiffLine>,
    opened: Set<Int>,
    twoColumns: Boolean,
): List<CompareRow> {
    val rows = mutableListOf<CompareRow>()
    var at = 0
    while (at < lines.size) {
        val same = lines[at].kind == DiffLineKind.UNCHANGED
        var end = at
        while (end < lines.size && (lines[end].kind == DiffLineKind.UNCHANGED) == same) end += 1
        val run = lines.subList(at, end)
        if (!same) {
            rows += if (twoColumns) run.sideBySide() else run.map { it.alone() }
            at = end
            continue
        }
        val head = if (at == 0) 0 else AROUND
        val tail = if (end == lines.size) 0 else AROUND
        if (run.size > head + tail + 1 && at !in opened) {
            rows += run.take(head).map { it.alone() }
            rows += CompareRow.Fold(at, run.size - head - tail)
            rows += run.takeLast(tail).map { it.alone() }
        } else {
            rows += run.map { it.alone() }
        }
        at = end
    }
    return rows
}

private fun DiffLine.alone() =
    CompareRow.Lines(
        first = takeIf { kind != DiffLineKind.ADDED },
        other = takeIf { kind != DiffLineKind.REMOVED },
    )

private fun List<DiffLine>.sideBySide(): List<CompareRow> {
    val (first, other) = partition { it.kind == DiffLineKind.REMOVED }
    return List(maxOf(first.size, other.size)) { CompareRow.Lines(first.getOrNull(it), other.getOrNull(it)) }
}

/** Two versions of a text, line by line (SPEC §6.7), as part of a list. */
internal fun LazyListScope.lineComparison(
    compared: Compared,
    rows: List<CompareRow>,
    names: SideNames,
    twoColumns: Boolean,
    onOpen: (Int) -> Unit,
    onRetry: () -> Unit,
) {
    item { SectionTitle(R.string.compare_title) }
    when (compared) {
        Compared.Working -> {
            item { Note(stringResource(R.string.compare_working)) }
        }

        is Compared.Failed -> {
            item {
                Note(stringResource(R.string.compare_failed) + " " + stringResource(compared.problem.headline))
                TextButton(onRetry, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.try_again)) }
            }
        }

        is Compared.Done -> {
            done(compared, rows, names, twoColumns, onOpen)
        }
    }
}

private fun LazyListScope.done(
    compared: Compared.Done,
    rows: List<CompareRow>,
    names: SideNames,
    twoColumns: Boolean,
    onOpen: (Int) -> Unit,
) {
    val words =
        when {
            compared.status == CompareStatus.TOO_LARGE -> R.string.compare_large
            compared.status == CompareStatus.NOT_TEXT -> R.string.compare_not_text
            compared.onlyLineEndings -> R.string.compare_endings
            compared.onlyFirst + compared.onlyOther == 0 -> R.string.compare_same
            else -> null
        }
    if (words != null) return item { Note(stringResource(words)) }
    item {
        Column(Modifier.semantics(mergeDescendants = true) {}) {
            Only(REMOVED, compared.onlyFirst, names.first)
            Only(ADDED, compared.onlyOther, names.other)
        }
        if (compared.coarse) Note(stringResource(R.string.compare_coarse))
        if (twoColumns) {
            Row(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                listOf(names.first, names.other).forEach {
                    Text(
                        it,
                        Modifier.weight(1f).padding(horizontal = 16.dp, vertical = 4.dp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        }
    }
    items(rows) { row ->
        when (row) {
            is CompareRow.Fold -> Fold(row, onOpen)
            is CompareRow.Lines -> if (twoColumns) TwoColumns(row, names) else OneColumn(row, names)
        }
    }
}

@Composable
private fun Only(
    sign: String,
    count: Int,
    place: String,
) {
    if (count > 0) Note("$sign " + pluralStringResource(R.plurals.compare_only, count, count, place))
}

@Composable
private fun Fold(
    fold: CompareRow.Fold,
    onOpen: (Int) -> Unit,
) = Text(
    "⋯ " + pluralStringResource(R.plurals.compare_same_lines, fold.count, fold.count),
    Modifier
        .fillMaxWidth()
        .clickable(onClickLabel = stringResource(R.string.compare_show)) { onOpen(fold.start) }
        .heightIn(min = 48.dp)
        .padding(horizontal = 16.dp, vertical = 14.dp)
        .testTag("fold"),
    color = MaterialTheme.colorScheme.primary,
    style = MaterialTheme.typography.labelMedium,
)

// Neither version is the right one, so neither is red or green.
private val FIRST = Color(0xFFEF6C00).copy(alpha = LINE_TINT)
private val OTHER = Color(0xFF00897B).copy(alpha = LINE_TINT)

@Composable
private fun CompareRow.Lines.spoken(names: SideNames): String {
    val empty = stringResource(R.string.compare_empty_line)
    val one = first?.text?.ifBlank { empty }
    val two = other?.text?.ifBlank { empty }
    if (first != null && first === other) return one.orEmpty()
    return listOfNotNull(
        one?.let { stringResource(R.string.compare_only_line, names.first, it) },
        two?.let { stringResource(R.string.compare_only_line, names.other, it) },
    ).joinToString("\n")
}

@Composable
private fun OneColumn(
    row: CompareRow.Lines,
    names: SideNames,
) {
    val (sign, tint) =
        when {
            row.other == null -> REMOVED to FIRST
            row.first == null -> ADDED to OTHER
            else -> " " to Color.Transparent
        }
    val line = row.other ?: row.first ?: return
    LineRow(line.rightLine ?: line.leftLine, sign, line.text, tint, row.spoken(names))
}

@Composable
private fun TwoColumns(
    row: CompareRow.Lines,
    names: SideNames,
) {
    val said = row.spoken(names)
    val same = row.first === row.other
    val nothing = MaterialTheme.colorScheme.surfaceContainerHighest.copy(alpha = 0.5f)
    Row(
        Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .semantics(mergeDescendants = true) { contentDescription = said },
        verticalAlignment = Alignment.Top,
    ) {
        val cell = Modifier.weight(1f).fillMaxHeight()

        @Composable
        fun Cell(
            line: DiffLine?,
            number: UInt?,
            sign: String,
            tint: Color,
        ) = LineRow(
            number,
            if (same || line == null) " " else sign,
            line?.text.orEmpty(),
            if (line == null) {
                nothing
            } else if (same) {
                Color.Transparent
            } else {
                tint
            },
            spoken = null,
            cell,
        )
        Cell(row.first, row.first?.leftLine, REMOVED, FIRST)
        Cell(row.other, row.other?.rightLine, ADDED, OTHER)
    }
}
