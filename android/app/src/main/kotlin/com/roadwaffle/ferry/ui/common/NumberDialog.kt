package com.roadwaffle.ferry.ui.common

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import com.roadwaffle.ferry.R

/** What was typed as a number within its limits; `null` for anything else. */
internal fun numberIn(
    text: String,
    range: IntRange,
): Int? = text.trim().toIntOrNull()?.takeIf { it in range }

/** Asks for one number, and says between which two it has to be. */
@Composable
internal fun NumberDialog(
    @StringRes title: Int,
    /** What is counted: days, megabytes. */
    @StringRes unit: Int,
    range: IntRange,
    initial: Int?,
    onDismiss: () -> Unit,
    onNumber: (Int) -> Unit,
) {
    var text by rememberSaveable { mutableStateOf(initial?.toString().orEmpty()) }
    val number = numberIn(text, range)
    val focus = remember { FocusRequester() }
    val done = {
        if (number != null) {
            onDismiss()
            onNumber(number)
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(done, enabled = number != null) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(title)) },
        text = {
            OutlinedTextField(
                text,
                { text = it },
                Modifier.fillMaxWidth().focusRequester(focus).testTag("number"),
                label = { Text(stringResource(unit)) },
                supportingText = { Text(stringResource(R.string.limit_range, range.first, range.last)) },
                isError = text.isNotEmpty() && number == null,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { done() }),
                singleLine = true,
            )
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}
