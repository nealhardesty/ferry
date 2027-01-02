package com.roadwaffle.ferry.ui.common

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.words.FileNames
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What is renamed, or made, and what it may not be called. */
internal class Naming(
    val title: Int,
    val confirm: Int,
    val initial: String,
    /** The names in the folder, as far as they are known: one of them is refused, never replaced (SPEC §9.1). */
    val taken: Set<String> = emptySet(),
    /** The name it has, when it has one. */
    val old: String? = null,
)

/** A new folder, with the first name that is free. */
@Composable
internal fun newFolderNaming(taken: Set<String>): Naming =
    Naming(
        R.string.folder_new_title,
        R.string.folder_new,
        FileNames.free(stringResource(R.string.folder_new)) { it in taken },
        taken,
    )

internal fun renaming(
    name: String,
    taken: Set<String>,
): Naming = Naming(R.string.rename, R.string.rename, name, taken, old = name)

/**
 * Asks for the name of a file or a folder, and says while it is typed why it cannot be used. What was typed stays
 * when it could not be done, with the reason under it.
 */
@Composable
internal fun FileNameDialog(
    naming: Naming,
    onDismiss: () -> Unit,
    /** Does the work. What it throws is said here. */
    commit: suspend (String) -> Unit,
) {
    var name by rememberSaveable(stateSaver = TextFieldValue.Saver) {
        // The ending usually stays, so only what is before it is marked.
        mutableStateOf(TextFieldValue(naming.initial, TextRange(0, FileNames.split(naming.initial).first.length)))
    }
    var works by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<Problem?>(null) }
    val scope = rememberCoroutineScope()
    val focus = remember { FocusRequester() }
    val fault = FileNames.fault(name.text, naming.taken, naming.old)
    val done: () -> Unit = {
        val chosen = name.text.trim()
        when {
            works || fault != null -> {}

            chosen == naming.old -> {
                onDismiss()
            }

            else -> {
                works = true
                failed = null
                scope.launch {
                    try {
                        // A phone that is turned meanwhile does not leave it half done.
                        withContext(NonCancellable) { commit(chosen) }
                        onDismiss()
                    } catch (stopped: CancellationException) {
                        throw stopped
                    } catch (error: Exception) {
                        failed = error.problem()
                    } finally {
                        works = false
                    }
                }
            }
        }
    }
    AlertDialog(
        onDismissRequest = { if (!works) onDismiss() },
        confirmButton = {
            if (works) {
                CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
            } else {
                TextButton(done, enabled = fault == null) { Text(stringResource(naming.confirm)) }
            }
        },
        dismissButton = { TextButton(onDismiss, enabled = !works) { Text(stringResource(R.string.cancel)) } },
        title = {
            AwayFromFold()
            Text(stringResource(naming.title))
        },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = {
                    if (it.text != name.text) failed = null
                    name = it
                },
                modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("name"),
                label = { Text(stringResource(R.string.folder_name)) },
                isError = failed != null || (fault != null && name.text.isNotEmpty()),
                supportingText = { Wrong(fault.takeIf { name.text.isNotEmpty() }, failed) },
                keyboardOptions =
                    KeyboardOptions(
                        capitalization = KeyboardCapitalization.None,
                        autoCorrectEnabled = false,
                        imeAction = ImeAction.Done,
                    ),
                keyboardActions = KeyboardActions(onDone = { done() }),
                singleLine = true,
            )
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

/** Under the name: why it cannot be used, or why it could not be given. Nothing while it is well. */
@Composable
private fun Wrong(
    fault: FileNames.Fault?,
    failed: Problem?,
) {
    val words =
        when {
            fault != null -> {
                stringResource(fault.words)
            }

            // All there is to know of it. A code under it would only be in the way.
            failed?.headline == R.string.error_name -> {
                "${stringResource(failed.headline)} ${stringResource(failed.advice)}"
            }

            failed != null -> {
                "${stringResource(failed.headline)} ${stringResource(failed.advice)}\n" +
                    stringResource(R.string.details, failed.code)
            }

            else -> {
                return
            }
        }
    Text(words, Modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("name-problem"))
}
