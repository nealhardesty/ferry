package com.roadwaffle.ferry.ui.transfers

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.isActive
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ClashChoice
import uniffi.ferry_ffi.ClashQuestion
import uniffi.ferry_ffi.MobileDataQuestion
import uniffi.ferry_ffi.TransferKind
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferState
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** Copies, moves and deletes: what is under way and what is over. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TransfersScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    LaunchedEffect(state.jobs) { ferry.transfers.see() }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.transfers_title)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                if (state.jobs.any { !it.isActive }) {
                    TextButton(ferry.transfers::clear) { Text(stringResource(R.string.transfers_clear)) }
                }
            },
        )
    }) { padding ->
        if (state.jobs.isEmpty()) {
            return@Scaffold EmptyState(
                Drawing.MOORED,
                R.drawable.ic_check,
                stringResource(R.string.transfers_none),
                stringResource(R.string.transfers_none_body),
                Modifier.padding(padding),
            )
        }
        LazyColumn(Modifier.padding(padding).testTag("transfers"), contentPadding = readable()) {
            items(state.jobs, key = { it.id }) { job ->
                Column {
                    ListRow(
                        title = job.title(context),
                        icon = job.icon(),
                        tint =
                            if (job.state == TransferState.FAILED) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                        detail = job.detail(context),
                        trailing = {
                            when {
                                job.isActive -> {
                                    SymbolButton(R.drawable.ic_stop, R.string.stop) { ferry.transfers.stop(job.id) }
                                }

                                job.canResume -> {
                                    SymbolButton(R.drawable.ic_refresh, R.string.transfers_go_on) {
                                        ferry.transfers.goOn(job.id)
                                    }
                                }
                            }
                        },
                    )
                    if (job.isActive) Progress(job, Modifier.padding(start = 56.dp, end = 16.dp, bottom = 8.dp))
                }
            }
        }
    }
}

@Composable
private fun Progress(
    job: TransferRecord,
    modifier: Modifier = Modifier,
) {
    val total = job.bytesTotal
    if (total == null || total == 0uL) {
        LinearProgressIndicator(modifier.fillMaxWidth())
    } else {
        val part = (job.bytesDone.toDouble() / total.toDouble()).toFloat().coerceIn(0f, 1f)
        LinearProgressIndicator({ part }, modifier.fillMaxWidth())
    }
}

/** At the top of the sidebar while something is copied, or when a copy went wrong: the way to the list. */
@Composable
fun TransfersButton(
    ferry: Ferry,
    onOpen: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val failed = state.jobs.count { it.state == TransferState.FAILED }
    if (state.active.isEmpty() && failed == 0) return
    IconButton(onOpen) {
        BadgedBox({
            if (failed > 0) Badge { Text(failed.toString()) }
        }) { Symbol(R.drawable.ic_swap_vert, description = stringResource(R.string.transfers_title)) }
    }
}

/** One line at the foot of every screen while something is copied, or when a copy could not be made. */
@Composable
fun TransferStrip(
    ferry: Ferry,
    onOpen: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val seen by ferry.transfers.seen.collectAsStateWithLifecycle()
    val job = state.active.firstOrNull() ?: return FailedStrip(state.failedSince(seen), onOpen, ferry.transfers::see)
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        modifier = Modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("transfer-strip"),
    ) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(job.icon())
                Text(job.title(LocalContext.current), style = MaterialTheme.typography.bodyMedium)
            }
            Progress(job)
        }
    }
}

/** What could not be done, until somebody looks or puts it away: it is not said anywhere else. */
@Composable
private fun FailedStrip(
    failed: List<TransferRecord>,
    onOpen: () -> Unit,
    onSeen: () -> Unit,
) {
    if (failed.isEmpty()) return
    val colors = MaterialTheme.colorScheme
    Surface(
        color = colors.errorContainer,
        modifier = Modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("transfer-failed"),
    ) {
        Row(
            Modifier.padding(start = 16.dp, end = 4.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Symbol(R.drawable.ic_error)
            Text(
                failed.singleOrNull()?.ending(LocalContext.current)
                    ?: pluralStringResource(R.plurals.transfers_failed, failed.size, failed.size),
                Modifier.weight(1f).padding(vertical = 8.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
            SymbolButton(R.drawable.ic_close, R.string.close, onClick = onSeen)
        }
    }
}

/** What a copy or a move stops for until somebody answers, one question at a time. */
@Composable
fun TransferQuestions(ferry: Ferry) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val clash = state.question
    val large = state.mobileData
    if (clash != null) {
        ClashDialog(ferry, clash)
    } else if (large != null) {
        MobileDataDialog(ferry, large, state.jobs.first { it.id == large.transferId })
    }
}

/** A large copy on mobile data, before anything of it is sent or received (SPEC §9.7). */
@Composable
private fun MobileDataDialog(
    ferry: Ferry,
    question: MobileDataQuestion,
    job: TransferRecord,
) = AlertDialog(
    // Only an answer closes it, or Wi-Fi: the job waits.
    onDismissRequest = {},
    title = {
        AwayFromFold()
        Text(job.title(LocalContext.current))
    },
    text = { Text(question.words(LocalContext.current)) },
    confirmButton = {
        TextButton({ ferry.transfers.useMobileData(question) }) { Text(stringResource(R.string.transfers_go_on)) }
    },
    dismissButton = {
        TextButton({ ferry.transfers.stop(question.transferId) }) { Text(stringResource(R.string.cancel)) }
    },
)

private fun MobileDataQuestion.words(context: Context): String {
    if (unknownFiles > 0uL && bytes == 0uL) return context.getString(R.string.mobile_unknown)
    val words =
        when {
            unknownFiles > 0uL -> R.string.mobile_least
            resumed -> R.string.mobile_most
            else -> R.string.mobile_size
        }
    return context.getString(words, bytes(context, bytes))
}

/** A name that is taken stops one job, and asks (SPEC §9.1). */
@Composable
private fun ClashDialog(
    ferry: Ferry,
    question: ClashQuestion,
) {
    val context = LocalContext.current
    var all by remember(question.transferId) { mutableStateOf(false) }

    fun answer(choice: ClashChoice) = ferry.transfers.answer(question, choice, all)
    AlertDialog(
        // Only an answer closes it: the job waits.
        onDismissRequest = {},
        title = { Text(stringResource(R.string.clash_title, question.existing.name)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.clash_there, question.existing.facts(context)))
                Text(stringResource(R.string.clash_new, question.incoming.facts(context)))
                Row(
                    Modifier.fillMaxWidth().clickable { all = !all },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(all, { all = it })
                    Text(stringResource(R.string.clash_all))
                }
            }
        },
        confirmButton = {
            Column(horizontalAlignment = Alignment.End) {
                TextButton({ answer(ClashChoice.KEEP_BOTH) }) { Text(stringResource(R.string.conflict_both)) }
                TextButton({ answer(ClashChoice.REPLACE) }) { Text(stringResource(R.string.clash_replace)) }
                TextButton({ answer(ClashChoice.SKIP) }) { Text(stringResource(R.string.clash_skip)) }
            }
        },
        dismissButton = {
            TextButton({ ferry.transfers.stop(question.transferId) }) { Text(stringResource(R.string.stop)) }
        },
    )
}

private fun BrowseItem.facts(context: Context): String =
    listOfNotNull(size?.let { bytes(context, it) }, modifiedMs?.takeIf { it > 0 }?.let { date(context, it) })
        .joinToString(" · ")

fun TransferRecord.icon(): Int =
    when {
        state == TransferState.FAILED -> R.drawable.ic_error
        state == TransferState.DONE -> R.drawable.ic_check
        kind == TransferKind.DELETE -> R.drawable.ic_delete
        else -> R.drawable.ic_arrow_forward
    }

/** "Copying Photos: it could not be finished". */
fun TransferRecord.ending(context: Context): String =
    when (state) {
        TransferState.FAILED -> context.getString(R.string.spoken_transfer_failed, title(context))
        TransferState.CANCELLED -> context.getString(R.string.spoken_transfer_stopped, title(context))
        else -> title(context)
    }

/** "Copying Photos", "Deleted 3 items". */
fun TransferRecord.title(context: Context): String {
    val one = sourcePaths.singleOrNull()?.let(::lastName)
    val what =
        when {
            one != null -> one

            // Nothing is named in or out of a vault (SPEC §10.5), not even how many.
            sourcePaths.isEmpty() -> context.getString(R.string.transfer_files)

            else -> context.resources.getQuantityString(R.plurals.items, sourcePaths.size, sourcePaths.size)
        }
    val over = state == TransferState.DONE
    return context.getString(
        when (kind) {
            TransferKind.MOVE -> if (over) R.string.transfer_moved else R.string.transfer_moving
            TransferKind.DELETE -> if (over) R.string.transfer_deleted else R.string.transfer_deleting
            TransferKind.COMPRESS -> if (over) R.string.transfer_compressed else R.string.transfer_compressing
            TransferKind.EXTRACT -> if (over) R.string.transfer_extracted else R.string.transfer_extracting
            else -> if (over) R.string.transfer_copied else R.string.transfer_copying
        },
        what,
    )
}

private fun TransferRecord.detail(context: Context): String? =
    when (state) {
        TransferState.QUEUED -> {
            context.getString(R.string.transfer_queued)
        }

        TransferState.RUNNING -> {
            filesTotal?.let { context.getString(R.string.sync_progress, filesDone.toLong(), it.toLong()) }
        }

        TransferState.PAUSED, TransferState.INTERRUPTED -> {
            context.getString(R.string.transfer_interrupted)
        }

        TransferState.CANCELLED -> {
            context.getString(R.string.status_stopped)
        }

        TransferState.FAILED -> {
            val problem = failure(errorCode ?: "internal")
            listOfNotNull(
                errorPath,
                context.getString(problem.headline) + " " + context.getString(problem.advice),
                context.getString(R.string.details, problem.code),
            ).joinToString("\n")
        }

        TransferState.DONE -> {
            finishedMs?.let {
                com.roadwaffle.ferry.words
                    .ago(context, it)
            }
        }
    }
