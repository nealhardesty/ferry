package com.roadwaffle.ferry.ui.transfers

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.key
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ClashChoice
import uniffi.ferry_ffi.ClashQuestion
import uniffi.ferry_ffi.MobileDataQuestion
import uniffi.ferry_ffi.TransferRecord

/** What a copy or a move stops for until somebody answers, one question at a time, and what of it did not work. */
@Composable
fun TransferQuestions(ferry: Ferry) {
    val state by ferry.transfers.state.collectAsStateWithLifecycle()
    val later by ferry.transfers.later.collectAsStateWithLifecycle()
    val problem by ferry.transfers.problem.collectAsStateWithLifecycle()
    val clash = state.questions.firstOrNull { it.key !in later }
    val large = state.mobileData
    if (clash != null) {
        ClashDialog(ferry, clash)
    } else if (large != null) {
        MobileDataDialog(ferry, large, state.jobs.first { it.id == large.transferId })
    }
    ProblemDialog(problem, ferry.transfers::problemSeen)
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
        val places by ferry.places.state.collectAsStateWithLifecycle()
        Text(job.title(LocalContext.current, places))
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

/** A name that is taken stops one job, and asks (SPEC §9.2). Put off, the job waits and the list has the question. */
@Composable
private fun ClashDialog(
    ferry: Ferry,
    question: ClashQuestion,
) {
    val context = LocalContext.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val existing = question.existing
    val later = { ferry.transfers.putOff(question) }
    var all by remember(question.transferId) { mutableStateOf(false) }

    fun answer(choice: ClashChoice) = ferry.transfers.answer(question, choice, all)
    AlertDialog(
        onDismissRequest = later,
        title = {
            AwayFromFold()
            Text(stringResource(R.string.clash_title, existing.name))
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(places.describe(existing.locationId, parentPath(existing.path)))
                Text(stringResource(R.string.clash_there, existing.facts(context)))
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
            TextButton(later) { Text(stringResource(R.string.clash_later)) }
        },
    )
}

private fun BrowseItem.facts(context: Context): String =
    listOfNotNull(size?.let { bytes(context, it) }, modifiedMs?.takeIf { it > 0 }?.let { date(context, it) })
        .joinToString(" · ")
