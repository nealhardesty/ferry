package com.roadwaffle.ferry.ui.transfers

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.isOver
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import com.roadwaffle.ferry.words.problem
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferReport
import uniffi.ferry_ffi.TransferState
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** One job: what it was, how it ended, and every item that failed, with the reason in words (SPEC §9.7). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TransferScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val job = state.jobs.firstOrNull { it.id == id }
    // Its vault locked, or it was cleared in another window.
    LaunchedEffect(job == null) { if (job == null) onBack() }
    if (job == null) return
    // Read again as it goes on: what failed is listed while the rest is still copied.
    val report = remember(job.state, job.filesDone) { ferry.transfers.report(id) }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(job.title(LocalContext.current, places), maxLines = 1, overflow = TextOverflow.Ellipsis) },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("transfer"), contentPadding = readable()) {
            item {
                Facts(job, places, report)
                if (!job.isOver) Progress(job, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                Controls(ferry, job)
            }
            failures(job, report)
        }
    }
}

@Composable
private fun Facts(
    job: TransferRecord,
    places: PlacesState,
    report: TransferReport?,
) {
    val context = LocalContext.current
    Fact(R.string.transfer_status, stringResource(job.stateWords()))
    job.sourceLocationId?.let { from ->
        Fact(R.string.transfer_from, places.describe(from, parentPath(job.sourcePaths.firstOrNull().orEmpty())))
    }
    job.destLocationId?.let { Fact(R.string.transfer_into, places.describe(it, job.destPath.orEmpty())) }
    job.arrived(report?.failureCount)?.let { done ->
        Fact(
            R.string.transfer_count,
            job.filesTotal?.let { stringResource(R.string.sync_progress, done.toLong(), it.toLong()) }
                ?: done.toString(),
        )
    }
    // The bytes of what failed are counted too.
    if (job.bytesDone > 0uL &&
        job.state != TransferState.FAILED
    ) {
        Fact(R.string.info_size, bytes(context, job.bytesDone))
    }
    job.finishedMs?.let { Fact(R.string.transfer_ended, ago(context, it)) }
}

@Composable
private fun Fact(
    name: Int,
    value: String,
) = Row(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp).semantics(mergeDescendants = true) {},
    Arrangement.spacedBy(16.dp),
) {
    Text(stringResource(name))
    Text(
        value,
        Modifier.weight(1f),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.End,
    )
}

@Composable
private fun Controls(
    ferry: Ferry,
    job: TransferRecord,
) {
    val question = job.question
    when {
        question != null -> {
            OutlinedButton(
                { ferry.transfers.askAgain(question) },
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            ) { Text(stringResource(R.string.transfers_answer)) }
        }

        job.goesOn -> {
            val failed = job.state == TransferState.FAILED
            Button(
                { ferry.transfers.goOn(job.id) },
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp).testTag("transfer-again"),
            ) { Text(stringResource(if (failed) R.string.transfers_again else R.string.transfers_resume)) }
            Note(stringResource(R.string.transfers_skips))
        }

        job.canResume -> {
            Note(stringResource(R.string.transfer_nameless))
        }
    }
}

private fun LazyListScope.failures(
    job: TransferRecord,
    report: TransferReport?,
) {
    val failed = report?.failures.orEmpty()
    if (failed.isNotEmpty()) {
        item(key = "failed") { SectionTitle(R.string.transfer_not_done) }
        items(failed) { one ->
            val problem = one.error.problem()
            ListRow(
                title = lastName(one.path),
                icon = R.drawable.ic_error,
                tint = MaterialTheme.colorScheme.error,
                detail =
                    listOf(
                        stringResource(problem.headline),
                        stringResource(problem.advice),
                        stringResource(R.string.details, problem.code),
                    ).joinToString("\n"),
            )
        }
        val more = (report?.failureCount ?: 0uL).toInt() - failed.size
        if (more > 0) item(key = "more") { Note(pluralStringResource(R.plurals.transfer_more, more, more)) }
        return
    }
    val code = job.errorCode ?: return
    item(key = "failed") {
        SectionTitle(R.string.transfer_not_done)
        val problem = failure(code)
        ListRow(
            title = job.errorPath?.let(::lastName)?.ifEmpty { null } ?: stringResource(problem.headline),
            icon = R.drawable.ic_error,
            tint = MaterialTheme.colorScheme.error,
            detail =
                listOfNotNull(
                    stringResource(problem.headline).takeIf { !job.errorPath.isNullOrEmpty() },
                    stringResource(problem.advice),
                    stringResource(R.string.details, problem.code),
                ).joinToString("\n"),
        )
        // Of several that failed, only the first is written down.
        if (report == null) Note(stringResource(R.string.transfer_forgotten))
    }
}
