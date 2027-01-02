package com.roadwaffle.ferry.ui.editor

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.SaveMode

/** One thing that can be done about a question. */
internal class Answer(
    val words: Int,
    val isFinal: Boolean = false,
    val onClick: () -> Unit,
)

/** More answers than fit beside each other stand one under the other, the safest first. */
@Composable
internal fun Question(
    title: String,
    body: String?,
    answers: List<Answer>,
    onDismiss: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    confirmButton = {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End) {
            for (answer in answers) {
                TextButton(answer.onClick) {
                    Text(
                        stringResource(answer.words),
                        color = if (answer.isFinal) MaterialTheme.colorScheme.error else Color.Unspecified,
                    )
                }
            }
        }
    },
    title = { Text(title) },
    text = body?.let { { Text(it) } },
)

/** What a save asks: somebody else changed the file, or took it away. */
@Composable
internal fun SaveQuestions(text: OpenText) {
    when (text.saving) {
        Saving.Changed -> {
            Question(
                stringResource(R.string.editor_changed, text.name),
                stringResource(R.string.editor_changed_advice),
                listOf(
                    Answer(R.string.conflict_both) { text.save(SaveMode.CONFLICT_COPY) },
                    Answer(R.string.editor_replace_theirs, isFinal = true) { text.save(SaveMode.OVERWRITE) },
                    Answer(R.string.editor_discard_mine, isFinal = true) { text.discardAndReload() },
                    Answer(R.string.cancel) { text.answered() },
                ),
            ) { text.answered() }
        }

        Saving.Gone -> {
            Question(
                stringResource(R.string.editor_gone, text.name),
                stringResource(R.string.editor_gone_advice),
                listOf(
                    Answer(R.string.editor_save_again) { text.saveAgain() },
                    Answer(R.string.cancel) { text.answered() },
                ),
            ) { text.answered() }
        }

        else -> {}
    }
}

/** Asked when a text with changes is closed. */
@Composable
internal fun LeaveQuestion(
    name: String,
    onSave: () -> Unit,
    onDiscard: () -> Unit,
    onStay: () -> Unit,
) = Question(
    stringResource(R.string.editor_save_question, name),
    null,
    listOf(
        Answer(R.string.save, onClick = onSave),
        Answer(R.string.git_discard_confirm, isFinal = true, onClick = onDiscard),
        Answer(R.string.editor_keep_editing, onClick = onStay),
    ),
    onStay,
)

@Composable
internal fun GoToLine(
    last: Int,
    onDismiss: () -> Unit,
    onLine: (Int) -> Unit,
) {
    var number by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val done = {
        number.toLongOrNull()?.let {
            onDismiss()
            onLine(it.coerceIn(1, last.toLong()).toInt())
        }
        Unit
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(done, enabled = number.isNotEmpty()) { Text(stringResource(R.string.pdf_go)) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.editor_go_to)) },
        text = {
            OutlinedTextField(
                number,
                { typed -> number = typed.filter(Char::isDigit).take(DIGITS) },
                Modifier.fillMaxWidth().focusRequester(focus).testTag("line-number"),
                label = { Text(stringResource(R.string.editor_go_to_range, last)) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { done() }),
                singleLine = true,
            )
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

private const val DIGITS = 9

/** What is to be known of the text, over it: what was kept, what went wrong, where it was saved. */
@Composable
internal fun Banners(text: OpenText) {
    val offer = text.offer
    val savedAs = text.savedAs
    when {
        offer != null -> {
            val time =
                DateUtils.getRelativeDateTimeString(
                    LocalContext.current,
                    offer.draft.keptMs,
                    DateUtils.MINUTE_IN_MILLIS,
                    DateUtils.WEEK_IN_MILLIS,
                    0,
                )
            val advice = if (offer.isOlder) R.string.editor_offer_older else R.string.editor_offer_advice
            Banner(
                stringResource(R.string.editor_offer, time.toString()),
                stringResource(advice),
                "editor-offer",
                listOf(
                    Answer(R.string.editor_restore) { text.restore() },
                    Answer(R.string.editor_discard_kept, isFinal = true) { text.refuse() },
                ),
            )
        }

        text.saving is Saving.Failed -> {
            val problem = (text.saving as Saving.Failed).problem
            Banner(
                stringResource(R.string.editor_not_saved),
                stringResource(problem.headline) + " " + stringResource(problem.advice),
                "editor-not-saved",
                listOf(Answer(R.string.try_again) { text.save() }),
            )
        }

        text.isMissing -> {
            Banner(stringResource(R.string.editor_missing), null, "editor-missing", emptyList())
        }

        savedAs != null -> {
            Banner(
                stringResource(R.string.editor_saved_as, savedAs),
                null,
                "editor-saved-as",
                listOf(Answer(R.string.ok) { text.readSavedAs() }),
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Banner(
    title: String,
    body: String?,
    tag: String,
    answers: List<Answer>,
) = Surface(
    Modifier.fillMaxWidth().testTag(tag),
    color = MaterialTheme.colorScheme.secondaryContainer,
) {
    // With the largest letters on a phone on its side it is no higher than half of what there is.
    Column(
        Modifier
            .heightIn(max = HIGHEST)
            .verticalScroll(rememberScrollState())
            .padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = if (answers.isEmpty()) 8.dp else 0.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
    ) {
        Text(title, style = MaterialTheme.typography.bodyMedium)
        if (body != null) Text(body, style = MaterialTheme.typography.bodySmall)
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            for (answer in answers) {
                TextButton(answer.onClick) {
                    Text(
                        stringResource(answer.words),
                        color = if (answer.isFinal) MaterialTheme.colorScheme.error else Color.Unspecified,
                    )
                }
            }
        }
    }
}

private val HIGHEST = 220.dp
