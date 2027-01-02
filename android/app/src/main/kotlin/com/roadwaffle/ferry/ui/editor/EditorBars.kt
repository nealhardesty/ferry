package com.roadwaffle.ferry.ui.editor

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import kotlinx.coroutines.launch

/** The name of the file, what is to be known of it, and what one does most. Everything else is in the menu. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EditorBar(
    model: EditorModel,
    onBack: () -> Unit,
    onEdit: () -> Unit,
    menu: @Composable (onDone: () -> Unit) -> Unit,
) {
    val text = model.text
    val phase = text.phase
    TopAppBar(
        title = {
            Column {
                Text(text.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val about = model.about()
                if (about != null) {
                    Text(
                        about,
                        Modifier.testTag("editor-about"),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.labelMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        },
        navigationIcon = { BackButton(onBack) },
        actions = {
            if (model.isEditing) {
                // Read anew with every change: Undo itself does not say when there is something to undo.
                val (canUndo, canRedo) =
                    remember(text.changes, text.content) {
                        text.content.canUndo() to
                            text.content.canRedo()
                    }
                IconButton({ model.view?.undo() }, enabled = canUndo) {
                    Symbol(R.drawable.ic_undo, description = stringResource(R.string.editor_undo))
                }
                IconButton({ model.view?.redo() }, enabled = canRedo) {
                    Symbol(R.drawable.ic_redo, description = stringResource(R.string.editor_redo))
                }
                if (text.saving == Saving.Running) {
                    Box(Modifier.size(48.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp)) }
                } else {
                    IconButton({ text.save() }, Modifier.testTag("save"), enabled = text.isDirty) {
                        Symbol(R.drawable.ic_save, description = stringResource(R.string.save))
                    }
                }
            } else if (phase is Phase.Page || phase == Phase.Whole) {
                IconButton(onEdit, Modifier.testTag("edit"), enabled = text.canEdit && text.offer == null) {
                    Symbol(R.drawable.ic_edit, description = stringResource(R.string.editor_edit))
                }
            }
            Menu(menu)
        },
    )
}

@Composable
private fun EditorModel.about(): String? {
    val phase = text.phase
    return when {
        phase is Phase.Page -> stringResource(R.string.editor_too_large_page, phase.number + 1, phase.count)
        phase != Phase.Whole -> null
        text.onlyRead == OnlyRead.READ_ONLY -> stringResource(R.string.folder_read_only)
        text.pen != null && !isEditing -> stringResource(R.string.editor_elsewhere)
        text.isDirty -> stringResource(R.string.editor_unsaved)
        else -> null
    }
}

@Composable
private fun Menu(entries: @Composable (onDone: () -> Unit) -> Unit) =
    Box {
        var opens by remember { mutableStateOf(false) }
        SymbolButton(R.drawable.ic_more_vert, R.string.more) { opens = true }
        DropdownMenu(opens, { opens = false }, scrollState = remember(opens) { ScrollState(0) }) {
            entries { opens = false }
        }
    }

@Composable
internal fun Entry(
    @StringRes words: Int,
    @DrawableRes icon: Int,
    enabled: Boolean = true,
    onClick: () -> Unit,
) = DropdownMenuItem({ Text(stringResource(words)) }, onClick, leadingIcon = { Symbol(icon) }, enabled = enabled)

/** What a text's menu begins with. [onDone] closes the menu. */
@Composable
internal fun TextEntries(
    model: EditorModel,
    looks: EditorLooks,
    onDone: () -> Unit,
    onGoTo: () -> Unit,
) {
    val text = model.text
    if (text.phase != Phase.Whole && text.phase !is Phase.Page) return
    Entry(R.string.editor_find, R.drawable.ic_search) {
        onDone()
        model.find(replacing = false)
    }
    if (model.isEditing) {
        Entry(R.string.editor_replace, R.drawable.ic_find_replace) {
            onDone()
            model.find(replacing = true)
        }
    }
    if (model.countsLines) {
        Entry(R.string.editor_go_to_menu, R.drawable.ic_go_to_line) {
            onDone()
            onGoTo()
        }
    }
    HorizontalDivider()
    if (model.countsLines) {
        Switched(R.string.editor_numbers, R.drawable.ic_line_numbers, looks.numbers, looks::showNumbers)
    }
    Switched(R.string.editor_wrap, R.drawable.ic_wrap_text, looks.wraps, looks::wrap)
    HorizontalDivider()
    if (model.isEditing) {
        if (text.isDirty) {
            Entry(R.string.editor_revert, R.drawable.ic_revert, enabled = text.saving != Saving.Running) {
                onDone()
                model.revert()
            }
        } else {
            Entry(R.string.editor_stop, R.drawable.ic_check) {
                onDone()
                text.stopEditing()
            }
        }
        HorizontalDivider()
    }
}

/** It stays open: one sees at once what it did. */
@Composable
private fun Switched(
    @StringRes words: Int,
    @DrawableRes icon: Int,
    on: Boolean,
    onChange: (Boolean) -> Unit,
) = DropdownMenuItem(
    { Text(stringResource(words)) },
    { onChange(!on) },
    leadingIcon = { Symbol(icon) },
    trailingIcon = { Checkbox(on, onCheckedChange = null) },
)

/** Looks for words, in the place of the bar, and puts others in theirs. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun EditorFindBar(model: EditorModel) {
    val focus = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf(allSelected(model.query)) }
    // What the field begins with is selected, also when it is opened again: typing replaces it.
    LaunchedEffect(model.query) { if (model.query != query.text) query = allSelected(model.query) }
    val keys =
        Modifier.onPreviewKeyEvent { event ->
            val isDown = event.type == KeyEventType.KeyDown
            when {
                event.key == Key.Escape -> {
                    if (isDown) model.endFinding()
                    true
                }

                event.key == Key.Enter && event.isShiftPressed -> {
                    if (isDown) model.step(-1)
                    true
                }

                event.key == Key.S && event.isCtrlPressed -> {
                    if (isDown && model.isEditing) model.text.save()
                    true
                }

                else -> {
                    false
                }
            }
        }
    Column(keys) {
        TopAppBar(
            title = {
                Field(
                    query,
                    {
                        query = it
                        // A moved cursor is no other word to look for.
                        if (it.text != model.query) model.queryChanged(it.text)
                    },
                    R.string.editor_find,
                    Modifier.focusRequester(focus).testTag("find"),
                    model.found(),
                ) { model.step(1) }
            },
            navigationIcon = { SymbolButton(R.drawable.ic_close, R.string.close) { model.endFinding() } },
            actions = {
                SymbolButton(R.drawable.ic_expand_less, R.string.pdf_previous) { model.step(-1) }
                SymbolButton(R.drawable.ic_expand_more, R.string.pdf_next) { model.step(1) }
            },
        )
        if (model.isReplacing && model.isEditing) {
            Row(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                var instead by remember { mutableStateOf(TextFieldValue(model.by)) }
                Field(
                    instead,
                    {
                        instead = it
                        model.by = it.text
                    },
                    R.string.editor_replace_with,
                    Modifier.weight(1f).testTag("replace-with"),
                    null,
                ) { model.replaceOne() }
                val isFound = (model.matches?.size ?: 0) > 0
                Column(horizontalAlignment = Alignment.End) {
                    TextButton(
                        model::replaceOne,
                        enabled = isFound,
                    ) { Text(stringResource(R.string.editor_replace_one)) }
                    TextButton({ scope.launch { model.replaceAll() } }, enabled = isFound) {
                        Text(stringResource(R.string.editor_replace_all))
                    }
                }
            }
        }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
}

private fun allSelected(words: String) = TextFieldValue(words, TextRange(0, words.length))

@Composable
private fun EditorModel.found(): String {
    val size = matches?.size ?: return ""
    return when {
        size == 0 -> stringResource(R.string.pdf_not_found)
        size >= Matches.MOST -> stringResource(R.string.editor_found_more, at + 1, size)
        else -> stringResource(R.string.viewer_position, at + 1, size)
    }
}

@Composable
private fun Field(
    words: TextFieldValue,
    onWords: (TextFieldValue) -> Unit,
    @StringRes label: Int,
    modifier: Modifier,
    about: String?,
    onDone: () -> Unit,
) = TextField(
    words,
    onWords,
    modifier.fillMaxWidth(),
    placeholder = { Text(stringResource(label), maxLines = 1, overflow = TextOverflow.Ellipsis) },
    suffix =
        about?.let {
            { Text(it, Modifier.testTag("found"), style = MaterialTheme.typography.labelMedium) }
        },
    // What is looked for in code is no sentence.
    keyboardOptions =
        KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Search),
    keyboardActions = KeyboardActions(onSearch = { onDone() }),
    singleLine = true,
)

/** One key of the row above the keyboard that writes a sign. */
private class Sign(
    val text: String,
    @param:StringRes val words: Int,
)

private val SIGNS =
    listOf(
        Sign("{", R.string.editor_sign_brace_open),
        Sign("}", R.string.editor_sign_brace_close),
        Sign("[", R.string.editor_sign_bracket_open),
        Sign("]", R.string.editor_sign_bracket_close),
        Sign("(", R.string.editor_sign_paren_open),
        Sign(")", R.string.editor_sign_paren_close),
        Sign("\"", R.string.editor_sign_quote),
        Sign("'", R.string.editor_sign_apostrophe),
        Sign("=", R.string.editor_sign_equals),
        Sign("/", R.string.editor_sign_slash),
        Sign("<", R.string.editor_sign_less),
        Sign(">", R.string.editor_sign_greater),
        Sign("_", R.string.editor_sign_underscore),
        Sign("#", R.string.editor_sign_number),
        Sign("|", R.string.editor_sign_bar),
        Sign("&", R.string.editor_sign_and),
    )

/** What a phone's keyboard hides behind two taps, and what it has not at all. */
@Composable
internal fun KeyRow(
    model: EditorModel,
    onHide: () -> Unit,
) = Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh) {
    Row(Modifier.fillMaxWidth().height(KEY).testTag("key-row"), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
            val view = { model.view }
            SymbolKey(R.drawable.ic_tab, R.string.editor_key_tab) { view()?.press("\t") }
            SymbolKey(R.drawable.ic_outdent, R.string.editor_key_outdent) { view()?.outdent() }
            SymbolKey(R.drawable.ic_indent, R.string.editor_key_indent) { view()?.indent() }
            SymbolKey(R.drawable.ic_undo, R.string.editor_undo) { view()?.undo() }
            SymbolKey(R.drawable.ic_redo, R.string.editor_redo) { view()?.redo() }
            for (sign in SIGNS) {
                Press(stringResource(sign.words), { view()?.press(sign.text) }) {
                    // As large as the letters that are typed, but never cut off by the row.
                    val size = with(LocalDensity.current) { 22.dp.toSp() }
                    Text(sign.text, fontFamily = FontFamily.Monospace, fontSize = size, textAlign = TextAlign.Center)
                }
            }
        }
        SymbolKey(R.drawable.ic_keyboard_hide, R.string.editor_key_hide, onHide)
    }
}

@Composable
private fun SymbolKey(
    @DrawableRes icon: Int,
    @StringRes words: Int,
    onClick: () -> Unit,
) = Press(stringResource(words), onClick) { Symbol(icon) }

@Composable
private fun Press(
    words: String,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) = Box(
    Modifier
        .widthIn(min = KEY)
        .height(KEY)
        // The text keeps the focus, or the keyboard would go.
        .focusProperties { canFocus = false }
        .clickable(role = Role.Button, onClick = onClick)
        .semantics { contentDescription = words },
    Alignment.Center,
) { Box(Modifier.clearAndSetSemantics {}) { content() } }

private val KEY = 48.dp

/** From page to page of a file that is too large to edit. */
@Composable
internal fun PagesBar(
    page: Phase.Page,
    onTurn: (Int) -> Unit,
) = Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
    Row(
        Modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .heightIn(min = 56.dp)
            .padding(horizontal = 8.dp),
        Arrangement.SpaceBetween,
        Alignment.CenterVertically,
    ) {
        Turn(R.string.editor_previous_page, page.number > 0) { onTurn(page.number - 1) }
        Turn(R.string.editor_next_page, page.number < page.count - 1) { onTurn(page.number + 1) }
    }
}

@Composable
private fun RowScope.Turn(
    @StringRes words: Int,
    enabled: Boolean,
    onClick: () -> Unit,
) = TextButton(onClick, Modifier.weight(1f, fill = false), enabled) {
    Text(stringResource(words), textAlign = TextAlign.Center)
}
