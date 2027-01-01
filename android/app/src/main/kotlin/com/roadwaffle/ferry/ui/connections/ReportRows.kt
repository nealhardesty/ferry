package com.roadwaffle.ferry.ui.connections

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.words.Problem
import uniffi.ferry_ffi.ConnectionReport
import uniffi.ferry_ffi.ReportLine
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** What a test found: one sentence, and under Details each thing it looked at (SPEC §16.2). */
@Composable
fun ReportRows(
    report: ConnectionReport?,
    /** What stopped it, in Ferry's words. */
    problem: Problem?,
) {
    if (problem != null) {
        ProblemRow(problem)
    } else if (report?.ok == true) {
        ListRow(
            title = stringResource(R.string.report_works),
            icon = R.drawable.ic_check_circle,
            modifier = Modifier.testTag("report"),
            detail = report.summary,
            tint = MaterialTheme.colorScheme.primary,
        )
    }
    if (report == null) return
    var open by rememberSaveable { mutableStateOf(false) }
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button) { open = !open }
            .heightIn(min = 48.dp)
            .padding(horizontal = 16.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Text(stringResource(R.string.report_details), style = MaterialTheme.typography.labelLarge)
        Symbol(if (open) R.drawable.ic_expand_less else R.drawable.ic_expand_more, Modifier.size(18.dp))
    }
    AnimatedVisibility(open) {
        SelectionContainer {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), Arrangement.spacedBy(8.dp)) {
                report.lines.forEach { Line(it) }
                val millis = report.millis.toLong()
                val took =
                    if (millis < SECOND) {
                        stringResource(R.string.report_millis, millis)
                    } else {
                        stringResource(R.string.report_seconds, millis / SECOND.toDouble())
                    }
                Text(
                    stringResource(R.string.report_took, took),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}

private const val SECOND = 1000L

@Composable
private fun Line(line: ReportLine) =
    Row(Modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.Top) {
        Symbol(
            if (line.ok) R.drawable.ic_check else R.drawable.ic_close,
            Modifier.size(18.dp),
            stringResource(if (line.ok) R.string.report_passed else R.string.report_failed),
            if (line.ok) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
        )
        Column(Modifier.width(0.dp).weight(1f).padding(start = 8.dp)) {
            Text(line.label, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodySmall)
            Text(line.value, style = MaterialTheme.typography.bodySmall)
        }
    }
