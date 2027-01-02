package com.roadwaffle.ferry.ui.syncs

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.LivePair
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.waitingWords
import uniffi.ferry_ffi.RunResult

/** How far a run is: the bar, and under it the file, how many of how many, and how much of how much. */
@Composable
internal fun LiveProgress(
    run: LiveRun,
    modifier: Modifier = Modifier,
    lines: Int = Int.MAX_VALUE,
) = Column(modifier) {
    RunBar(run)
    Text(
        run.line(LocalContext.current),
        Modifier.padding(top = 4.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = lines,
        overflow = TextOverflow.Ellipsis,
        style = MaterialTheme.typography.bodySmall,
    )
}

internal fun LiveRun.line(context: Context): String {
    if (fraction == null) return context.getString(R.string.sync_comparing)
    return listOfNotNull(
        file?.let(::lastName),
        context.getString(R.string.sync_progress, done.toLong(), total.toLong()).takeIf { total > 0u },
        context
            .getString(R.string.live_bytes, bytes(context, bytesDone), bytes(context, bytesTotal))
            .takeIf { bytesTotal > 0u },
    ).joinToString(" · ")
}

/** Each of the other folders while a run goes on. With one of them the bar says it all. */
@Composable
internal fun LivePairs(
    run: LiveRun,
    name: @Composable (Long) -> String,
) {
    if (run.pairs.size < 2) return
    for (pair in run.pairs) {
        Row(
            title = name(pair.pairId),
            icon =
                when (pair.result) {
                    null -> R.drawable.ic_sync
                    RunResult.DONE -> R.drawable.ic_check
                    RunResult.WAITING -> R.drawable.ic_schedule
                    RunResult.FAILED -> R.drawable.ic_error
                    else -> R.drawable.ic_warning
                },
            detail = pair.words(LocalContext.current),
        )
    }
}

internal fun LivePair.words(context: Context): String {
    val all = total
    return when (result) {
        RunResult.WAITING -> context.getString(waitingWords(detail))
        RunResult.STOPPED_BY_GUARD -> context.getString(R.string.status_needs_approval)
        RunResult.FAILED -> context.getString(R.string.run_unfinished)
        RunResult.DONE -> context.getString(R.string.done)
        RunResult.DONE_WITH_ISSUES -> context.getString(R.string.status_problems)
        null -> inNumbers(context, all)
    }
}

private fun LivePair.inNumbers(
    context: Context,
    all: ULong?,
): String =
    when {
        all == null -> {
            context.getString(R.string.live_reading)
        }

        done == 0uL -> {
            context.resources.getQuantityString(R.plurals.plan_changes, all.toInt(), all.toInt())
        }

        // What is skipped is counted as done too, and is no change.
        else -> {
            context.getString(R.string.sync_progress, minOf(done, all).toLong(), all.toLong())
        }
    }
