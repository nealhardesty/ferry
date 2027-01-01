package com.roadwaffle.ferry.ui.common

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalView
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import androidx.navigationevent.findViewTreeNavigationEventDispatcherOwner
import kotlinx.coroutines.launch

/**
 * A sheet from the foot of the screen, at once as tall as it needs to be. It has a window of its own, and Back goes to
 * that window. Every pane gives what is in it its own way back, which the sheet would inherit and wait on for ever: so
 * it answers Back where Back arrives (SPEC §27, 2026-12-30).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(
    onDismiss: () -> Unit,
    /** Whether what is behind it is darkened; not where the sheet changes that, which is then seen at once. */
    dims: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val close = { scope.launch { state.hide() }.invokeOnCompletion { onDismiss() } }
    // A dialog goes with Escape by itself; a sheet does not.
    val escapes =
        Modifier.onKeyEvent {
            val escape = it.key == Key.Escape
            if (escape && it.type == KeyEventType.KeyDown) close()
            escape
        }
    ModalBottomSheet(
        onDismiss,
        escapes,
        sheetState = state,
        scrimColor = if (dims) BottomSheetDefaults.ScrimColor else Color.Transparent,
    ) {
        val view = LocalView.current
        val here = remember(view) { view.findViewTreeNavigationEventDispatcherOwner() }
        if (here == null) {
            content()
        } else {
            CompositionLocalProvider(LocalNavigationEventDispatcherOwner provides here) {
                NavigationBackHandler(
                    rememberNavigationEventState(NavigationEventInfo.None),
                    onBackCompleted = { close() },
                )
                content()
            }
        }
    }
}
