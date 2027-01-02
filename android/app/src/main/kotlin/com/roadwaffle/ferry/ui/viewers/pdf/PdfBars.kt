package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.browse.MenuItem
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfSpeech

/** What one does with the document. How it looks is in Reading Options (SPEC §22.10). */
@Composable
internal fun PdfMenu(
    reader: PdfReader,
    onDone: () -> Unit,
) {
    val finds = reader.source?.reads == true
    if (finds) {
        MenuItem(R.string.pdf_find, R.drawable.ic_search) {
            onDone()
            reader.beginFinding()
        }
    }
    if (finds && reader.speech.state == PdfSpeech.State.OFF) {
        MenuItem(R.string.speech, R.drawable.ic_sound_on) {
            onDone()
            reader.speech.start(reader.page)
        }
    }
    if (reader.canBookmark) {
        val here = reader.bookmarkHere != null
        MenuItem(
            if (here) R.string.pdf_bookmark_remove else R.string.pdf_bookmark_add,
            if (here) R.drawable.ic_star_filled else R.drawable.ic_star,
        ) {
            onDone()
            reader.bookmark(!here)
        }
    }
    if (reader.inside != null) {
        MenuItem(R.string.pdf_take, R.drawable.ic_draft) {
            onDone()
            reader.taking = true
        }
    }
    if (finds || reader.canBookmark || reader.inside != null) HorizontalDivider()
}

/** Looks for words, in the place of the viewer's bar. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PdfFindBar(reader: PdfReader) {
    val focus = remember { FocusRequester() }
    TopAppBar(
        colors = TopAppBarDefaults.topAppBarColors(containerColor = reader.ground),
        title = {
            TextField(
                reader.query,
                reader::find,
                Modifier.fillMaxWidth().focusRequester(focus).testTag("pdf-query"),
                placeholder = { Text(stringResource(R.string.pdf_find)) },
                suffix = {
                    val found = reader.hits.size
                    Text(
                        when {
                            reader.query.isBlank() -> ""
                            found == 0 && reader.looking -> stringResource(R.string.pdf_looking)
                            found == 0 -> stringResource(R.string.pdf_not_found)
                            reader.foundMore -> stringResource(R.string.pdf_found_more, reader.hit + 1, found)
                            else -> stringResource(R.string.viewer_position, reader.hit + 1, found)
                        },
                        Modifier.testTag("pdf-found"),
                        style = MaterialTheme.typography.labelMedium,
                    )
                },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { reader.nextHit(1) }),
                singleLine = true,
            )
        },
        navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.close) { reader.endFinding() } },
        actions = {
            SymbolButton(R.drawable.ic_expand_less, R.string.pdf_previous) { reader.nextHit(-1) }
            SymbolButton(R.drawable.ic_expand_more, R.string.pdf_next) { reader.nextHit(1) }
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

@Composable
internal fun PasswordDialog(
    wrong: Boolean,
    onDismiss: () -> Unit,
    onPassword: (String) -> Unit,
) {
    var password by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val done = { if (password.isNotEmpty()) onPassword(password) }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(done, enabled = password.isNotEmpty()) { Text(stringResource(R.string.open)) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.pdf_locked)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.pdf_locked_note))
                OutlinedTextField(
                    password,
                    { password = it },
                    Modifier.fillMaxWidth().focusRequester(focus).testTag("pdf-password"),
                    label = { Text(stringResource(R.string.pdf_password)) },
                    isError = wrong && password.isEmpty(),
                    supportingText = {
                        if (wrong &&
                            password.isEmpty()
                        ) {
                            Text(stringResource(R.string.pdf_password_wrong))
                        }
                    },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { done() }),
                    singleLine = true,
                )
            }
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

/** Asks for the number of a page. One past the end is the last page. */
@Composable
internal fun GoToPage(
    reader: PdfReader,
    onDismiss: () -> Unit,
) {
    var number by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val done = {
        val to = number.toLongOrNull()
        if (to != null) {
            onDismiss()
            reader.go((to.coerceIn(1, reader.count.toLong()) - 1).toInt(), leap = true)
        }
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(done, enabled = number.isNotEmpty()) { Text(stringResource(R.string.pdf_go)) } },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.pdf_go_to)) },
        text = {
            OutlinedTextField(
                number,
                { typed -> number = typed.filter(Char::isDigit).take(9) },
                Modifier.fillMaxWidth().focusRequester(focus).testTag("pdf-number"),
                label = { Text(stringResource(R.string.pdf_number, reader.count)) },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { done() }),
                singleLine = true,
            )
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}
