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
    HIDDEN(KeyEvent.KEYCODE_PERIOD, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON, R.string.key_hidden),
    ;

    companion object {
        /** While a task covers the rest: what is under it is not to be worked unseen. */
        var held = false

        private val doing = Key.entries.associateWith { ArrayDeque<() -> Unit>() }

        internal fun add(
            key: Key,
            work: () -> Unit,
        ) = doing.getValue(key).addLast(work)

        internal fun remove(
            key: Key,
            work: () -> Unit,
        ) = doing.getValue(key).remove(work)

        /** Whether the keys meant something here. The screen that came last answers. */
        fun press(
            code: Int,
            event: KeyEvent,
        ): Boolean {
            if (held) return false
            val key = entries.firstOrNull { it.code == code && event.hasModifiers(it.modifiers) } ?: return false
            val work = doing.getValue(key).lastOrNull() ?: return false
            work()
            return true
        }

        /** For the system's own list of keys, Meta and the slash. */
        fun group(context: Context) =
            KeyboardShortcutGroup(
                context.getString(R.string.app_name),
                entries.map { KeyboardShortcutInfo(context.getString(it.words), it.code, it.modifiers) },
            )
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
    DisposableEffect(key, enabled) {
        val run = { now() }
        if (enabled) Key.add(key, run)
        onDispose { Key.remove(key, run) }
    }
}
