package com.roadwaffle.ferry.ui.editor

import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.rememberFetch
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.browse.show
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.viewers.MarkdownPage
import com.roadwaffle.ferry.ui.viewers.PageMay
import com.roadwaffle.ferry.ui.viewers.PageMayButton
import com.roadwaffle.ferry.ui.viewers.PageView
import com.roadwaffle.ferry.ui.viewers.closesWithVault
import com.roadwaffle.ferry.ui.viewers.touched
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.LocalArea
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.OnKey
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.ItemPlace

/** A text file: read, looked through and edited (SPEC §22.2). */
@Composable
internal fun EditorScreen(
    ferry: Ferry,
    locationId: Long,
    path: String,
    /** Straight into editing, when that is what was asked for. */
    editing: Boolean,
    onBack: () -> Unit,
    /** The zip that the file is in, when it is in one. */
    archive: ItemPlace? = null,
) {
    if (closesWithVault(ferry, locationId, isFile = true, onBack)) return
    val model = viewModel { EditorModel(ferry, locationId, path, archive, editing) }
    val context = LocalContext.current
    val resources = LocalResources.current
    model.onKept = { name ->
        val words = resources.getString(R.string.editor_kept, name)
        Toast.makeText(context.applicationContext, words, Toast.LENGTH_LONG).show()
    }
    val isSecret = !ferry.texts.drafts.mayWrite(locationId)
    Editor(ferry, model, locationId, archive, isSecret, onBack)
    LaunchedEffect(model.text.path) {
        ferry.vaultFiles.used(locationId, archive?.path ?: model.text.path)
        if (archive == null) quietly { ferry.core.noteRecent(locationId, model.text.path, isFolder = false) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Editor(
    ferry: Ferry,
    model: EditorModel,
    locationId: Long,
    archive: ItemPlace?,
    isSecret: Boolean,
    onBack: () -> Unit,
) {
    val text = model.text
    val context = LocalContext.current
    val looks = remember { EditorLooks(context) }
    val shell = LocalShell.current
    val area = LocalArea.current ?: shell.active
    var goesToLine by remember { mutableStateOf(false) }
    // What is done once the question of the unsaved changes is answered.
    var leaving by remember { mutableStateOf<(() -> Unit)?>(null) }
    var savesToLeave by remember { mutableStateOf(false) }
    var isTyping by remember { mutableStateOf(false) }
    val leave = { then: () -> Unit ->
        // In the other pane nothing is lost: it has the same text.
        if (text.isDirty && !text.isShownTwice) leaving = then else then()
    }
    BackHandler(text.isDirty && !text.isShownTwice) { leave(onBack) }
    BackHandler(model.isFinding) { model.endFinding() }
    val isThere = text.phase == Phase.Whole || text.phase is Phase.Page
    OnKey(Key.EDIT, text.canEdit && !model.isEditing && text.offer == null, model::edit)
    OnKey(Key.SAVE, model.isEditing) { text.save() }
    OnKey(Key.FIND, isThere) { model.find(replacing = false) }
    OnKey(Key.GO_TO_LINE, model.countsLines) {
        model.showsSource = true
        goesToLine = true
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { text.keepNow() }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { text.refresh() }
    Felt(text)
    Found(model)

    val open = rememberFetch(ferry, archive) { files, paths -> context.show(files.single(), paths.single()) }
    val share = rememberFetch(ferry, archive) { files, paths -> context.share(files, paths) }
    val here = listOf(ItemPlace(locationId, text.path))
    // A phone on its side with the keyboard open: what little is left is for the text. Hide Keyboard is in its row.
    var isLow by remember { mutableStateOf(false) }
    val low = with(LocalDensity.current) { LOW.roundToPx() }
    val hasKeyboard = WindowInsets.isImeVisible
    val hasKeys = hasKeyboard && model.isEditing && isTyping
    Scaffold(
        Modifier
            .touched { ferry.vaultFiles.used(locationId, archive?.path ?: text.path) }
            .onSizeChanged { isLow = it.height < low },
        containerColor = MaterialTheme.colorScheme.surface,
        topBar = {
            when {
                model.isFinding -> {
                    EditorFindBar(model)
                }

                !(isLow && hasKeys) -> {
                    EditorBar(model, { leave(onBack) }, model::edit) { onDone ->
                        TextEntries(model, looks, onDone) {
                            model.showsSource = true
                            goesToLine = true
                        }
                        if (!shell.two) {
                            Entry(R.string.pane_two, R.drawable.ic_splitscreen_side) {
                                onDone()
                                shell.openOther(area)
                            }
                        } else {
                            Entry(R.string.pane_close, R.drawable.ic_close) {
                                onDone()
                                leave { shell.close(area) }
                            }
                        }
                        // Another app would be given the file as it was saved last, which nobody expects here.
                        Entry(R.string.share, R.drawable.ic_share, enabled = !text.isDirty) {
                            onDone()
                            share(here)
                        }
                        Entry(R.string.viewer_other_app, R.drawable.ic_open_in_new, enabled = !text.isDirty) {
                            onDone()
                            open(here)
                        }
                    }
                }
            }
        },
        bottomBar = {
            (text.phase as? Phase.Page)?.let { page -> if (!hasKeyboard) PagesBar(page, text::turnTo) }
        },
    ) { padding ->
        Column(
            Modifier
                .padding(padding)
                .consumeWindowInsets(padding)
                .aboveKeyboard()
                .fillMaxSize()
                .testTag("editor"),
        ) {
            Banners(text)
            val space = Modifier.weight(1f).fillMaxWidth()
            when (val phase = text.phase) {
                Phase.Loading -> {
                    Waiting(space)
                }

                is Phase.Failed -> {
                    EmptyState(
                        R.drawable.ic_error,
                        stringResource(phase.problem.headline),
                        stringResource(phase.problem.advice),
                        space,
                        stringResource(if (phase.problem.retryable) R.string.try_again else R.string.viewer_other_app),
                    ) { if (phase.problem.retryable) text.load() else open(here) }
                }

                Phase.Whole, is Phase.Page -> {
                    val preview = model.preview.takeIf { phase == Phase.Whole && !model.isEditing }
                    if (preview != null) PreviewRow(model, preview)
                    val shown by followed(model, preview != null && !model.showsSource)
                    if (preview != null && !model.showsSource) {
                        shown.words?.let { PreviewPage(model, preview, it, space) } ?: Waiting(space)
                    } else {
                        TextArea(
                            model,
                            looks,
                            isSecret,
                            space,
                            onFocus = { isTyping = it },
                            onUsed = { ferry.vaultFiles.used(locationId, archive?.path ?: text.path) },
                            shown.text,
                        )
                    }
                }
            }
            if (hasKeys) KeyRow(model) { model.view?.hideSoftInput() }
        }
    }
    if (goesToLine) GoToLine(text.content.numbers, { goesToLine = false }) { line -> model.view?.goTo(line) }
    SaveQuestions(text)
    leaving?.let { then ->
        LeaveQuestion(
            text.name,
            onSave = {
                savesToLeave = true
                text.save()
            },
            onDiscard = {
                leaving = null
                text.discard()
                then()
            },
            onStay = { leaving = null },
        )
        LaunchedEffect(text.saving, text.isDirty, savesToLeave) {
            if (!savesToLeave || text.saving == Saving.Running) return@LaunchedEffect
            savesToLeave = false
            // What stands in the way of the save is said where the text is.
            leaving = null
            if (text.saving == Saving.Idle && !text.isDirty) then()
        }
    }
}

private val LOW = 480.dp

/** A short touch for a save that went well, which Android leaves out where touches are off. */
@Composable
private fun Felt(text: OpenText) {
    val view = LocalView.current
    var felt by remember(text) { mutableIntStateOf(text.saves) }
    LaunchedEffect(text.saves) {
        if (text.saves > felt) view.performHapticFeedback(HapticFeedbackConstants.CONFIRM)
        felt = text.saves
    }
}

/** Looks for the words again when they or the text change, and not with every letter. */
@Composable
private fun Found(model: EditorModel) {
    if (!model.isFinding) return
    val shown = if (model.isFollowing) model.followed ?: return else model.text.content
    LaunchedEffect(model.query, model.text.changes, shown) {
        delay(LOOK_AFTER_MS)
        model.look(shown)
    }
}

private const val LOOK_AFTER_MS = 150L

/** What a pane shows that does not hold the text: a copy that keeps up with it, as words or as a text. */
private class Followed(
    val words: String? = null,
    val text: FoldedText? = null,
)

@Composable
private fun followed(
    model: EditorModel,
    asWords: Boolean,
): androidx.compose.runtime.State<Followed> {
    val state = remember(model) { mutableStateOf(Followed()) }
    val copies = model.isFollowing && !asWords
    LaunchedEffect(model, asWords, copies) {
        if (!asWords && !copies) {
            model.followed = null
            state.value = Followed()
            return@LaunchedEffect
        }
        snapshotFlow { model.text.changes to model.text.content }.conflate().collect { (_, content) ->
            val shot = content.snapshot()
            val words = withContext(Dispatchers.Default) { FoldedText.takeOut(shot) }
            val copy = if (copies) withContext(Dispatchers.Default) { FoldedText(words) } else null
            model.followed = copy
            state.value = Followed(words, copy)
            // The longer a text is, the more there is to do for each letter of it.
            delay(FOLLOW_MS + words.length / FOLLOW_CHARS_A_MS)
        }
    }
    return state
}

private const val FOLLOW_MS = 400L
private const val FOLLOW_CHARS_A_MS = 4000

/**
 * Keeps clear of the keyboard, and of no more than that: below a pane there can be another, or the tabs, and the
 * keyboard covers those first. Every line counts on a phone with two panes.
 */
@Composable
private fun Modifier.aboveKeyboard(): Modifier {
    val keyboard = WindowInsets.ime
    var below by remember { mutableIntStateOf(0) }
    return onGloballyPositioned {
        below = it.findRootCoordinates().size.height - it.positionInRoot().y.roundToInt() - it.size.height
    }.layout { inside, room ->
        val covered = (keyboard.getBottom(this) - below).coerceIn(0, room.maxHeight)
        val placed = inside.measure(room.offset(vertical = -covered))
        layout(placed.width, placed.height + covered) { placed.place(0, 0) }
    }
}

@Composable
private fun PreviewRow(
    model: EditorModel,
    preview: Preview,
) = Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
    SingleChoiceSegmentedButtonRow {
        for ((index, words) in listOf(R.string.editor_preview, R.string.editor_source).withIndex()) {
            SegmentedButton(
                selected = model.showsSource == (index == 1),
                onClick = { model.showsSource = index == 1 },
                shape = SegmentedButtonDefaults.itemShape(index, 2),
            ) { Text(stringResource(words)) }
        }
    }
    Spacer(Modifier.weight(1f))
    if (preview == Preview.HTML && !model.showsSource) PageMayButton(model.may) { model.may = it }
}

@Composable
private fun PreviewPage(
    model: EditorModel,
    preview: Preview,
    words: String,
    modifier: Modifier,
) {
    val html =
        remember(words, preview) {
            when (preview) {
                Preview.MARKDOWN -> MarkdownPage.page(words, model.text.name)
                Preview.HTML -> words
                Preview.SVG -> SvgPage.page(words)
            }
        }
    val may = if (preview == Preview.HTML) model.may else PageMay()
    // Another view for each answer: nothing a page began under one goes on under the other.
    key(may) { PageView(html, may, plain = preview != Preview.HTML, modifier) { model.showsSource = true } }
}

@Composable
private fun TextArea(
    model: EditorModel,
    looks: EditorLooks,
    isSecret: Boolean,
    modifier: Modifier,
    onFocus: (Boolean) -> Unit,
    onUsed: () -> Unit,
    /** The copy, in a pane that follows. */
    followed: FoldedText?,
) {
    val text = model.text
    val content = (if (model.isFollowing) followed else text.content) ?: return Waiting(modifier)
    val material = MaterialTheme.colorScheme
    val colors = remember(material) { EditorColors(material) }
    val density = LocalDensity.current
    val context = LocalContext.current
    val focus by rememberUpdatedState(onFocus)
    val used by rememberUpdatedState(onUsed)
    val tooMuch = stringResource(R.string.editor_copy_too_much)
    val mayType = model.isEditing && !model.isFollowing
    val isKeyOfText = { code: Int, event: KeyEvent ->
        event.hasModifiers(KeyEvent.META_CTRL_ON) && Key.TEXT.any { it.code == code } && Key.press(code, event)
    }
    AndroidView(
        factory = {
            EditorView(it, isSecret, isKeyOfText).apply {
                colorScheme = colors
                this.mayType = mayType
                isLineNumberEnabled = looks.numbers && model.countsLines
                isWordwrap = looks.wraps
                show(content, model.language, isSameFile = false)
                keep(model.top)
                onMoved = {
                    used()
                    model.noticeMatch()
                }
                onTooMuch = { Toast.makeText(context, tooMuch, Toast.LENGTH_LONG).show() }
                setOnFocusChangeListener { _, has -> focus(has) }
                matches = model.matches
                model.view = this
            }
        },
        modifier = modifier.testTag("text"),
        update = { view ->
            if (view.colorScheme !== colors) view.colorScheme = colors
            val hasNumbers = looks.numbers && model.countsLines
            if (view.isLineNumberEnabled != hasNumbers) view.isLineNumberEnabled = hasNumbers
            if (view.isWordwrap != looks.wraps) view.isWordwrap = looks.wraps
            view.setLetters(density.density, density.fontScale)
            view.show(content, model.language, isSameFile = true)
            view.mayType = mayType
            view.isHighlightCurrentLine = mayType
            if (mayType && model.wantsKeyboard) view.beginTyping { model.wantsKeyboard = false }
        },
        onRelease = { view ->
            model.top = view.firstVisibleLine
            if (model.view === view) model.view = null
            focus(false)
            view.release()
        },
    )
}
