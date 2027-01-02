package com.roadwaffle.ferry.ui.transfers

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.ProgressIndicatorDefaults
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.TransfersState
import com.roadwaffle.ferry.runtime.isActive
import com.roadwaffle.ferry.runtime.isOver
import com.roadwaffle.ferry.ui.browse.Removable
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.readable
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferState
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** Copies, moves and deletes: what is under way and what is over (SPEC §16.2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TransfersScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onOpen: (Long) -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()

    /** What would take the only copy of something another app gave Ferry: asked about first. */
    var drops by remember { mutableStateOf<Pair<Int, () -> Unit>?>(null) }
    LaunchedEffect(state.jobs) { ferry.transfers.see() }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.transfers_title)) },
            navigationIcon = { BackButton(onBack) },
            actions = {
                if (state.over.isNotEmpty()) {
                    TextButton({
                        if (state.over.any(ferry.transfers::holdsFiles)) {
                            drops = R.string.transfers_clear_title to ferry.transfers::clear
                        } else {
                            ferry.transfers.clear()
                        }
                    }) { Text(stringResource(R.string.transfers_clear)) }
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
        List(ferry, state, onOpen, Modifier.padding(padding)) { job ->
            if (ferry.transfers.holdsFiles(job)) {
                drops = R.string.transfers_remove_title to { ferry.transfers.remove(job) }
            } else {
                ferry.transfers.remove(job)
            }
        }
    }
    drops?.let { (title, work) ->
        ConfirmDialog(
            stringResource(title),
            stringResource(R.string.transfers_drops),
            stringResource(R.string.remove),
            destructive = true,
            onDismiss = { drops = null },
        ) { work() }
    }
}

@Composable
private fun List(
    ferry: Ferry,
    state: TransfersState,
    onOpen: (Long) -> Unit,
    modifier: Modifier,
    onRemove: (TransferRecord) -> Unit,
) {
    val context = LocalContext.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    LazyColumn(modifier.testTag("transfers"), contentPadding = readable()) {
        if (state.open.isNotEmpty()) item(key = "open") { SectionTitle(R.string.transfers_active) }
        items(state.open, key = { it.id }) { job ->
            Column(Modifier.animateItem()) {
                ListRow(
                    title = job.title(context, places),
                    icon = job.icon(),
                    detail = job.detail(context, places),
                    onClick = { onOpen(job.id) },
                    trailing = { Work(ferry, job) },
                )
                Foot(ferry, job)
            }
        }
        if (state.open.size > AT_ONCE) item(key = "two") { Note(stringResource(R.string.transfers_two)) }
        if (state.over.isNotEmpty()) item(key = "over") { SectionTitle(R.string.transfers_over) }
        items(state.over, key = { it.id }) { job ->
            Removable(R.string.transfers_remove, onFolder = null, onRemove = { onRemove(job) }) { onMenu ->
                Surface {
                    ListRow(
                        title = job.title(context, places),
                        icon = job.icon(),
                        tint =
                            if (job.state == TransferState.FAILED) {
                                MaterialTheme.colorScheme.error
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                        detail = job.detail(context, places),
                        onLongClick = onMenu,
                        onClick = { onOpen(job.id) },
                    )
                }
            }
        }
    }
}

/** How many jobs the core works at (SPEC §9.2). */
private const val AT_ONCE = 2

/** Pause or Resume, and Cancel. What is copied already stays, so neither asks. */
@Composable
private fun Work(
    ferry: Ferry,
    job: TransferRecord,
) = Row {
    if (job.isActive) {
        SymbolButton(R.drawable.ic_pause, R.string.transfers_pause) { ferry.transfers.pause(job.id) }
    } else if (job.goesOn) {
        SymbolButton(R.drawable.ic_play_arrow, R.string.transfers_resume) { ferry.transfers.goOn(job.id) }
    }
    SymbolButton(R.drawable.ic_close, R.string.cancel) { ferry.transfers.stop(job.id) }
}

/** What a job that is not over has under its name: its question, or how far it is. */
@Composable
private fun Foot(
    ferry: Ferry,
    job: TransferRecord,
) {
    val question = job.question
    val modifier = Modifier.padding(start = 56.dp, end = 16.dp, bottom = 8.dp)
    if (question != null) {
        OutlinedButton({ ferry.transfers.askAgain(question) }, modifier.testTag("transfer-answer")) {
            Text(stringResource(R.string.transfers_answer))
        }
    } else {
        Progress(job, modifier)
    }
}

@Composable
internal fun Progress(
    job: TransferRecord,
    modifier: Modifier = Modifier,
    track: Color = ProgressIndicatorDefaults.linearTrackColor,
) {
    val part = job.part
    when {
        part != null -> LinearProgressIndicator({ part }, modifier.fillMaxWidth(), trackColor = track)
        job.isActive -> LinearProgressIndicator(modifier.fillMaxWidth(), trackColor = track)
    }
}

/** How much of it is done: by bytes, or else by files. `null` until it was counted. */
internal val TransferRecord.part: Float?
    get() {
        val bytes = bytesTotal?.takeIf { it > 0uL }
        val files = filesTotal?.takeIf { it > 0uL }
        return when {
            bytes != null -> bytesDone.toDouble() / bytes.toDouble()
            files != null -> filesDone.toDouble() / files.toDouble()
            else -> return null
        }.toFloat().coerceIn(0f, 1f)
    }

/** In the bar of Browse and of the sidebar, as long as something is not over or went wrong: the way to the list. */
@Composable
fun TransfersButton(
    ferry: Ferry,
    onOpen: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    if (!state.isWorthALook) return
    IconButton(onOpen) {
        BadgedBox({
            when {
                state.questions.isNotEmpty() -> Badge { Text("?") }
                state.failed > 0 -> Badge { Text(state.failed.toString()) }
            }
        }) { Symbol(R.drawable.ic_swap_vert, description = stringResource(R.string.transfers_title)) }
    }
}

/**
 * One line at the foot of every screen while something has been copied for more than a moment, when a name is taken
 * and the answer was put off, or when a copy could not be made.
 */
@Composable
fun TransferStrip(
    ferry: Ferry,
    modifier: Modifier = Modifier,
    onOpen: () -> Unit,
) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val seen by ferry.transfers.seen.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val showing by ferry.transfers.showing.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val asks = state.active.firstOrNull { it.question != null }
    // The newest that works; for the moment after the last one, how that ended.
    val job = asks ?: state.active.firstOrNull { it.state == TransferState.RUNNING } ?: state.active.firstOrNull()
    val last = job ?: state.jobs.firstOrNull()?.takeIf { it.state == TransferState.DONE }
    if (!showing ||
        last == null
    ) {
        return FailedStrip(state.failedSince(seen), places, modifier, onOpen, ferry.transfers::see)
    }
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        modifier = modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("transfer-strip"),
    ) {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), Arrangement.spacedBy(6.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Symbol(last.icon())
                val title = last.title(context, places)
                Text(
                    if (asks == null) title else stringResource(R.string.transfers_waits, title),
                    Modifier.weight(1f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium,
                )
                if (state.active.size >
                    1
                ) {
                    Text("+${state.active.size - 1}", style = MaterialTheme.typography.labelLarge)
                }
            }
            // The strip has the color a bar's track has by itself.
            val track = MaterialTheme.colorScheme.onSecondaryContainer.copy(alpha = 0.2f)
            when {
                last.isOver -> LinearProgressIndicator({ 1f }, Modifier.fillMaxWidth(), trackColor = track)
                asks == null -> Progress(last, track = track)
            }
        }
    }
}

/** What could not be done, until somebody looks or puts it away: it is not said anywhere else. */
@Composable
private fun FailedStrip(
    failed: List<TransferRecord>,
    places: PlacesState,
    modifier: Modifier,
    onOpen: () -> Unit,
    onSeen: () -> Unit,
) {
    if (failed.isEmpty()) return
    val colors = MaterialTheme.colorScheme
    Surface(
        color = colors.errorContainer,
        modifier = modifier.fillMaxWidth().clickable(onClick = onOpen).testTag("transfer-failed"),
    ) {
        Row(
            Modifier.padding(start = 16.dp, end = 4.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Symbol(R.drawable.ic_error)
            Text(
                failed.singleOrNull()?.ending(LocalContext.current, places)
                    ?: pluralStringResource(R.plurals.transfers_failed, failed.size, failed.size),
                Modifier.weight(1f).padding(vertical = 8.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
            SymbolButton(R.drawable.ic_close, R.string.close, onClick = onSeen)
        }
    }
}
