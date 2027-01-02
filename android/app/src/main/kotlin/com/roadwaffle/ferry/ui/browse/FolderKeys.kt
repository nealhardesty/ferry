package com.roadwaffle.ferry.ui.browse

import android.content.Context
import android.view.KeyEvent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.rightClick
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind

/**
 * What a keyboard and a screen reader need of a row or a cell: which one the focus is on, the menu by its key,
 * the whole of it said as one line, and what can be done with it without finding the button at its end.
 */
@Composable
internal fun Modifier.worked(
    shown: Shown,
    /** Not while other things are ticked and this one cannot be. */
    works: Boolean = true,
    onMenu: () -> Unit,
): Modifier {
    val context = LocalContext.current
    val latest by rememberUpdatedState(shown)
    val model = shown.model
    val own = remember { { latest } }
    DisposableEffect(model) { onDispose { if (model.focused === own) model.focused = null } }
    val line = spoken(context, shown.item, shown.git?.let { stringResource(it.words()) })
    val actions =
        if (shown.ticked != null || !works) {
            emptyList()
        } else {
            shown.actions(onMenu).map { (words, act) ->
                CustomAccessibilityAction(stringResource(words)) {
                    act()
                    true
                }
            }
        }
    return rightClick(shown.ticked == null && works, onMenu)
        .onFocusChanged {
            if (it.hasFocus) {
                model.focused = own
            } else if (model.focused === own) {
                model.focused = null
            }
        }.onKeyEvent {
            val event = it.nativeKeyEvent
            val asks =
                event.keyCode == KeyEvent.KEYCODE_MENU ||
                    (event.keyCode == KeyEvent.KEYCODE_F10 && event.isShiftPressed)
            if (asks && event.action == KeyEvent.ACTION_DOWN && shown.ticked == null && works) onMenu()
            asks
        }.semantics {
            contentDescription = line
            customActions = actions
        }
}

/** The most used of a row's menu, and the menu itself for the rest. */
private fun Shown.actions(onMenu: () -> Unit): List<Pair<Int, () -> Unit>> {
    val isHere = onOpenSource == null
    return listOfNotNull(
        R.string.more to onMenu,
        (R.string.info to onInfo),
        onSelect?.takeIf { isHere }?.let { R.string.select to it },
        (R.string.share to onShare).takeIf { isHere && item.isReadable && item.kind == ItemKind.FILE },
        (R.string.copy_to to { onAct(ActKind.COPY) }).takeIf {
            isHere && item.isReadable && !item.isShare &&
                onPage == null
        },
        (R.string.move_to to { onAct(ActKind.MOVE) }).takeIf {
            isHere && item.isChanged && item.isReadable &&
                onPage == null
        },
        (R.string.delete to { onAct(ActKind.DELETE) }).takeIf { isHere && item.isChanged },
    )
}

private val BrowseItem.isChanged: Boolean get() = !isShare && !readOnly

/** A row as it is read aloud, the same on every platform: name, kind, size, date, and each mark in words. */
internal fun spoken(
    context: Context,
    item: BrowseItem,
    git: String? = null,
): String {
    val parts = mutableListOf(item.name)
    if (item.isDamaged) {
        parts += context.getString(R.string.folder_damaged)
        parts += context.getString(R.string.spoken_damaged)
        return parts.joinToString()
    }
    parts += kindWords(context, item)
    if (item.kind != ItemKind.FOLDER) item.size?.let { parts += bytes(context, it) }
    item.modifiedMs?.takeIf { it > 0 }?.let { parts += date(context, it) }
    if (item.hidden) parts += context.getString(R.string.spoken_hidden)
    item.mark?.words()?.let { parts += context.getString(it) }
    git?.let { parts += it }
    if (item.source != null) parts += context.getString(R.string.spoken_elsewhere)
    return parts.joinToString()
}

/** The keys that work on what is ticked, or else on the row with the focus (SPEC §22.8). */
@Composable
internal fun FolderKeys(
    model: FolderModel,
    items: List<BrowseItem>,
    selected: Set<String>?,
    onSelect: (Set<String>) -> Unit,
    onInfo: (BrowseItem) -> Unit,
    onDelete: (List<String>) -> Unit,
) {
    OnKey(Key.SELECT_ALL, items.any { !it.isShare }) { onSelect(items.map { it.path }.toSet()) }
    OnKey(Key.INFO) {
        val one =
            if (selected == null) model.focused?.invoke()?.item else items.singleOrNull { it.path in selected }
        one?.let(onInfo)
    }
    OnKey(Key.PREVIEW, selected == null) {
        model.focused
            ?.invoke()
            ?.takeIf { it.item.kind == ItemKind.FILE }
            ?.onClick
            ?.invoke()
    }
    OnKey(Key.DELETE) {
        val focused =
            model.focused
                ?.invoke()
                ?.takeIf { it.onOpenSource == null }
                ?.item
        val those = if (selected == null) listOfNotNull(focused) else items.filter { it.path in selected }
        // As in the menu: all of it can be deleted, or nothing is offered.
        if (those.isNotEmpty() && those.all { it.isChanged && it.source == null }) onDelete(those.map { it.path })
    }
}
