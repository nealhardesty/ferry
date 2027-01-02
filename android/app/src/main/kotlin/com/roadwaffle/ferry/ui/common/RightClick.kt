package com.roadwaffle.ferry.ui.common

import android.os.SystemClock
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.material3.DropdownMenu
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.LayoutDirection

/** Where the mouse asked for a menu a moment ago, in the window. The menu that opens takes it. */
internal object RightClicked {
    private const val FRESH_MS = 500L
    private var at: Offset? = null
    private var since = 0L

    fun put(
        spot: Offset,
        now: Long = SystemClock.uptimeMillis(),
    ) {
        at = spot
        since = now
    }

    /** `null` when the menu was opened another way: the click before it was for something else. */
    fun take(now: Long = SystemClock.uptimeMillis()): Offset? {
        val spot = at?.takeIf { now - since <= FRESH_MS }
        at = null
        return spot
    }
}

/**
 * A mouse's right button opens the menu that a long press opens, as on an iPad. It is heard before anything else
 * in the row, so that the row is neither opened nor ticked nor carried.
 */
@Composable
internal fun Modifier.rightClick(
    enabled: Boolean = true,
    onMenu: () -> Unit,
): Modifier {
    if (!enabled) return this
    val open by rememberUpdatedState(onMenu)
    val place = remember { arrayOfNulls<LayoutCoordinates>(1) }
    return onGloballyPositioned { place[0] = it }.pointerInput(Unit) {
        awaitEachGesture {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            if (event.type != PointerEventType.Press || !event.buttons.isSecondaryPressed) return@awaitEachGesture
            val change = event.changes.first()
            if (change.isConsumed) return@awaitEachGesture
            event.changes.forEach { it.consume() }
            place[0]?.takeIf { it.isAttached }?.let { RightClicked.put(it.localToWindow(change.position)) }
            open()
        }
    }
}

/** A menu that hangs from its button, or stands where a right click asked for it: a row can be wide. */
@Composable
internal fun BoxScope.PointedMenu(
    open: Boolean,
    onDismiss: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    var button by remember { mutableStateOf(Rect.Zero) }
    Box(Modifier.matchParentSize().onGloballyPositioned { button = it.boundsInWindow() })
    // Held until it opens again: it is still seen while it goes.
    val held = remember { Held() }
    if (open && !held.open) held.spot = RightClicked.take()
    held.open = open
    val toRight = LocalLayoutDirection.current == LayoutDirection.Ltr
    val offset =
        held.spot?.let { at ->
            with(LocalDensity.current) {
                val along = if (toRight) at.x - button.left else button.right - at.x
                DpOffset(along.toDp(), (at.y - button.bottom).toDp())
            }
        } ?: DpOffset.Zero
    DropdownMenu(open, onDismiss, offset = offset, content = content)
}

/** Where a menu stands as long as it is open. */
private class Held {
    var open = false
    var spot: Offset? = null
}
