package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfSpeech
import com.roadwaffle.ferry.ui.viewers.pdf.words.TextOptions
import uniffi.ferry_ffi.ReadingLayout

private val ReadingLayout.words
    get() =
        when (this) {
            ReadingLayout.CONTINUOUS -> R.string.pdf_continuous
            ReadingLayout.SINGLE -> R.string.pdf_single
            ReadingLayout.DOUBLE -> R.string.pdf_double
            ReadingLayout.DOUBLE_TITLE -> R.string.pdf_double_title
        }

/** What the viewer's menu says about the document: how its pages stand comes first (SPEC §22.10). */
@Composable
internal fun PdfMenu(
    reader: PdfReader,
    onDone: () -> Unit,
) {
    SectionTitle(R.string.pdf_layout)
    for (one in ReadingLayout.entries) {
        Choice(one.words, one == reader.layout) {
            onDone()
            reader.choose(one)
        }
    }
    HorizontalDivider()
    if (reader.source?.reads == true) {
        DropdownMenuItem(
            { Text(stringResource(R.string.pdf_find)) },
            {
                onDone()
                reader.beginFinding()
            },
            leadingIcon = { Symbol(R.drawable.ic_search) },
        )
    }
    if (reader.source?.reads == true) {
        DropdownMenuItem(
            { Text(stringResource(R.string.speech)) },
            {
                onDone()
                reader.speech.start(reader.page)
            },
            enabled = reader.speech.state == PdfSpeech.State.OFF,
            leadingIcon = { Symbol(R.drawable.ic_sound_on) },
        )
        TextOptions(reader.ferry, reader.asText, reader::showAsText)
    }
    if (reader.canBookmark) {
        val here = reader.bookmarkHere != null
        DropdownMenuItem(
            { Text(stringResource(if (here) R.string.pdf_bookmark_remove else R.string.pdf_bookmark_add)) },
            {
                onDone()
                reader.bookmark(!here)
            },
            leadingIcon = { Symbol(if (here) R.drawable.ic_star_filled else R.drawable.ic_star) },
        )
    }
    if (reader.inside != null) {
        DropdownMenuItem(
            { Text(stringResource(R.string.pdf_take)) },
            {
                onDone()
                reader.taking = true
            },
            leadingIcon = { Symbol(R.drawable.ic_draft) },
        )
    }
    Choice(R.string.pdf_dark, reader.dark) {
        onDone()
        reader.darken(!reader.dark)
    }
    Choice(R.string.pdf_trim, reader.trims) {
        onDone()
        reader.trimMargins(!reader.trims)
    }
    if (reader.layout != ReadingLayout.CONTINUOUS) {
        Choice(R.string.pdf_right_to_left, reader.rightToLeft) {
            onDone()
            reader.turnRightToLeft(!reader.rightToLeft)
        }
    }
    HorizontalDivider()
}

@Composable
private fun Choice(
    words: Int,
    on: Boolean,
    onChoose: () -> Unit,
) = DropdownMenuItem(
    { Text(stringResource(words)) },
    onChoose,
    Modifier.semantics { selected = on },
    leadingIcon = { if (on) Symbol(R.drawable.ic_check) },
)

/** Looks for words, in the place of the viewer's bar. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PdfFindBar(reader: PdfReader) {
    val focus = remember { FocusRequester() }
    TopAppBar(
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

/** Every page small, and the pages that were marked. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PdfContents(
    reader: PdfReader,
    onDismiss: () -> Unit,
) = Sheet(onDismiss) {
    var marks by remember { mutableStateOf(false) }
    val go: (Int) -> Unit = {
        onDismiss()
        reader.go(it, leap = true)
    }
    if (reader.canBookmark) {
        PrimaryTabRow(if (marks) 1 else 0) {
            Tab(!marks, { marks = false }, text = { Text(stringResource(R.string.pdf_pages)) })
            Tab(marks, { marks = true }, text = { Text(stringResource(R.string.pdf_bookmarks)) })
        }
    }
    if (!marks) {
        LazyVerticalGrid(
            GridCells.Adaptive(96.dp),
            Modifier.testTag("pdf-pages"),
            rememberLazyGridState(reader.page),
            PaddingValues(12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            items(reader.count) { SmallPage(reader, it) { go(it) } }
        }
    } else if (reader.bookmarks.isEmpty()) {
        EmptyState(
            R.drawable.ic_star,
            stringResource(R.string.pdf_no_bookmarks),
            stringResource(R.string.pdf_no_bookmarks_note),
            Modifier.height(280.dp),
        )
    } else {
        LazyColumn {
            items(reader.bookmarks.size) { at ->
                val page = reader.bookmarks[at]
                Row(
                    title = stringResource(R.string.pdf_page, page + 1),
                    icon = R.drawable.ic_star_filled,
                    onClick = { go(page) },
                    trailing = {
                        SymbolButton(
                            R.drawable.ic_delete,
                            R.string.pdf_bookmark_remove,
                        ) { reader.bookmark(page, false) }
                    },
                )
            }
        }
    }
}

@Composable
private fun SmallPage(
    reader: PdfReader,
    index: Int,
    onGo: () -> Unit,
) {
    val part = reader.shown(index)
    val picture by produceState<ImageBitmap?>(null, reader, index) {
        value = reader.beside?.draw(index, part, SMALL, (SMALL * part.height / part.width).toInt())?.asImageBitmap()
    }
    val words = stringResource(R.string.pdf_page, index + 1)
    val here = index in reader.onScreen
    Column(
        Modifier.clickable(onClick = onGo).semantics(mergeDescendants = true) { contentDescription = words },
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        val frame =
            Modifier
                .fillMaxWidth()
                .aspectRatio(part.width / part.height)
                .border(
                    if (here) 3.dp else 1.dp,
                    if (here) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
                ).background(Color.White)
        Box(frame) { picture?.let { Image(it, null, Modifier.fillMaxWidth()) } }
        Text("${index + 1}", Modifier.padding(top = 4.dp), style = MaterialTheme.typography.labelMedium)
    }
}

private const val SMALL = 240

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
