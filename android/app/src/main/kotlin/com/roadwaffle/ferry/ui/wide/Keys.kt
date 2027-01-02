package com.roadwaffle.ferry.ui.wide

import android.content.Context
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import com.roadwaffle.ferry.R

/** What a keyboard can do from anywhere (SPEC §22.8): the iPad's keys, with Ctrl for Command and Alt for Option. */
enum class Key(
    val code: Int,
    val modifiers: Int,
    @param:StringRes val words: Int,
) {
    SIDEBAR(KeyEvent.KEYCODE_S, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_sidebar),
    BROWSE(KeyEvent.KEYCODE_1, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.nav_browse),
    SYNCS(KeyEvent.KEYCODE_2, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.nav_syncs),
    RECENTS(KeyEvent.KEYCODE_3, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.nav_recents),
    SEARCH(KeyEvent.KEYCODE_F, KeyEvent.META_CTRL_ON, R.string.search),
    NEW_FOLDER(KeyEvent.KEYCODE_N, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON, R.string.folder_new),
    SYNC(KeyEvent.KEYCODE_R, KeyEvent.META_CTRL_ON, R.string.sync_now),
    TRANSFERS(KeyEvent.KEYCODE_T, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON, R.string.shortcut_transfers),
    REFRESH(KeyEvent.KEYCODE_R, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON, R.string.refresh),
    TWO_PANES(KeyEvent.KEYCODE_P, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_two_panes),
    OTHER_PANE(KeyEvent.KEYCODE_O, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_other_pane),
    ENLARGE(KeyEvent.KEYCODE_ENTER, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_enlarge),
    COPY_OVER(KeyEvent.KEYCODE_C, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_copy_over),
    MOVE_OVER(KeyEvent.KEYCODE_M, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON, R.string.key_move_over),
    HIDDEN(KeyEvent.KEYCODE_PERIOD, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON, R.string.key_hidden),
    VIEW_LIST(KeyEvent.KEYCODE_1, KeyEvent.META_CTRL_ON, R.string.key_view_list),
    VIEW_ICONS(KeyEvent.KEYCODE_2, KeyEvent.META_CTRL_ON, R.string.key_view_icons),
    VIEW_TREE(KeyEvent.KEYCODE_3, KeyEvent.META_CTRL_ON, R.string.key_view_tree),
    VIEW_SLIDESHOW(KeyEvent.KEYCODE_4, KeyEvent.META_CTRL_ON, R.string.key_view_slideshow),
    TREE_OPEN(KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.META_CTRL_ON, R.string.key_tree_open),
    TREE_CLOSE(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.META_CTRL_ON, R.string.key_tree_close),
    TREE_CLOSE_ALL(
        KeyEvent.KEYCODE_DPAD_LEFT,
        KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON,
        R.string.key_tree_close_all,
    ),
    NEW_FILE(KeyEvent.KEYCODE_N, KeyEvent.META_CTRL_ON, R.string.key_new_file),
    SELECT_ALL(KeyEvent.KEYCODE_A, KeyEvent.META_CTRL_ON, R.string.select_all),
    INFO(KeyEvent.KEYCODE_I, KeyEvent.META_CTRL_ON, R.string.info),
    PREVIEW(KeyEvent.KEYCODE_SPACE, 0, R.string.key_preview),
    DELETE(KeyEvent.KEYCODE_FORWARD_DEL, 0, R.string.delete),
    ;

    companion object {
        /** While a task covers the rest: what is under it is not to be worked unseen. */
        var held = false

        /** The pane in use. A key never works in the other one. */
        var pane = Area.MAIN

        /** What a key does, and in which pane; `null` for what is about the whole window. */
        private class Work(
            val area: Area?,
            val run: () -> Unit,
        )

        private val doing = Key.entries.associateWith { ArrayDeque<Work>() }

        /** Returns what takes it away again. */
        internal fun add(
            key: Key,
            area: Area?,
            work: () -> Unit,
        ): () -> Unit {
            val one = Work(area, work)
            doing.getValue(key).addLast(one)
            return { doing.getValue(key).remove(one) }
        }

        /** Whether the keys meant something here. The screen that came last in the pane in use answers. */
        fun press(
            code: Int,
            event: KeyEvent,
        ): Boolean {
            if (held) return false
            val key = of(code, event) ?: return false
            val work = doing.getValue(key).lastOrNull { it.area == null || it.area == pane } ?: return false
            work.run()
            return true
        }

        private fun of(
            code: Int,
            event: KeyEvent,
        ): Key? {
            // Command Delete of the iPad: with Ctrl, either of a keyboard's two keys.
            val deletes = code == KeyEvent.KEYCODE_DEL || code == KeyEvent.KEYCODE_FORWARD_DEL
            if (deletes && event.hasModifiers(KeyEvent.META_CTRL_ON)) return DELETE
            return entries.firstOrNull { it.code == code && event.hasModifiers(it.modifiers) }
        }

        private val WINDOW = setOf(SIDEBAR, BROWSE, SYNCS, RECENTS, TRANSFERS, TWO_PANES, OTHER_PANE, ENLARGE)

        /** For the system's own list of keys, Meta and the slash. */
        fun groups(context: Context): List<KeyboardShortcutGroup> {
            val info = { words: Int, code: Int, modifiers: Int ->
                KeyboardShortcutInfo(context.getString(words), code, modifiers)
            }
            val (window, folder) = entries.partition { it in WINDOW }
            return listOf(
                KeyboardShortcutGroup(
                    context.getString(R.string.key_folder),
                    listOf(info(R.string.key_open, KeyEvent.KEYCODE_ENTER, 0)) +
                        folder.map { info(it.words, it.code, it.modifiers) } +
                        info(R.string.key_menu, KeyEvent.KEYCODE_F10, KeyEvent.META_SHIFT_ON),
                ),
                KeyboardShortcutGroup(
                    context.getString(R.string.key_window),
                    listOf(info(R.string.key_back, KeyEvent.KEYCODE_ESCAPE, 0)) +
                        window.map { info(it.words, it.code, it.modifiers) },
                ),
            )
        }
    }
}

/** What a key does while this is on screen. */
@Composable
fun OnKey(
    key: Key,
    enabled: Boolean = true,
    work: () -> Unit,
) {
    val now by rememberUpdatedState(work)
    val area = LocalArea.current
    DisposableEffect(key, enabled, area) {
        val remove = if (enabled) Key.add(key, area) { now() } else null
        onDispose { remove?.invoke() }
    }
}
