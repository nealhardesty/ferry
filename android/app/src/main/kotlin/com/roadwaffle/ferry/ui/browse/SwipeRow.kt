package com.roadwaffle.ferry.ui.browse

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.ui.common.Symbol
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

/** One thing a swipe on a row brings out. */
internal class SwipeAct(
    @param:StringRes val words: Int,
    @param:DrawableRes val icon: Int,
    val ground: Color,
    val ink: Color,
    val work: () -> Unit,
)

/** Which row of a list stands open. Only one does, and it closes with Back and when the list is scrolled. */
@Stable
internal class SwipedRow {
    var key by mutableStateOf<Any?>(null)
}

/**
 * A row that a swipe moves aside, to what stands behind its ends. A swipe does nothing by itself: what it brings out
 * has to be tapped, and a delete still asks. A finger that was held first carries the row ([carried]), and the
 * system's Back takes what begins at the screen's edge before this hears of it.
 */
@Composable
internal fun SwipeRow(
    key: Any,
    open: SwipedRow,
    /** What a swipe away from the start brings out. */
    start: List<SwipeAct>,
    end: List<SwipeAct>,
    content: @Composable () -> Unit,
) {
    if (start.isEmpty() && end.isEmpty()) return content()
    val density = LocalDensity.current
    val width = with(density) { ACT.toPx() }
    val fast = with(density) { FAST.toPx() }
    val rightToLeft = LocalLayoutDirection.current == LayoutDirection.Rtl
    val moved = remember { Animatable(0f) }
    val scope = rememberCoroutineScope()
    val most = start.size * width
    val least = -end.size * width
    val state = rememberDraggableState { by -> scope.launch { moved.snapTo((moved.value + by).coerceIn(least, most)) } }
    val isOpen = open.key == key
    LaunchedEffect(isOpen) { if (!isOpen) moved.animateTo(0f) }
    // Here and not in the folder: when this row goes, whatever closed it, Back leaves the folder again.
    if (isOpen) BackHandler { open.key = null }
    Box(
        Modifier.draggable(
            state,
            Orientation.Horizontal,
            reverseDirection = rightToLeft,
            onDragStarted = { open.key = key },
            onDragStopped = { speed ->
                val at = moved.value
                val side = if (at > 0) most else least
                val opens =
                    at != 0f && side != 0f &&
                        (if (abs(speed) > fast) speed > 0 == side > 0 else abs(at) > abs(side) / 2)
                moved.animateTo(if (opens) side else 0f)
                if (!opens && open.key == key) open.key = null
            },
        ),
    ) {
        if (moved.value != 0f) {
            Behind(
                if (moved.value > 0) start else end,
                Modifier.matchParentSize(),
                if (moved.value > 0) Arrangement.Start else Arrangement.End,
            ) { open.key = null }
        }
        Box(
            Modifier
                .offset { IntOffset(moved.value.roundToInt(), 0) }
                .then(if (moved.value == 0f) Modifier else Modifier.background(MaterialTheme.colorScheme.surface)),
        ) {
            content()
            if (isOpen && moved.value != 0f) {
                // A tap on a row that stands open closes it, and opens nothing.
                Box(
                    Modifier
                        .matchParentSize()
                        .clickable(remember { MutableInteractionSource() }, indication = null) { open.key = null },
                )
            }
        }
    }
}

/** There only while the row stands open, for whatever works the screen: a finger, a voice or a switch. */
@Composable
private fun Behind(
    acts: List<SwipeAct>,
    modifier: Modifier,
    side: Arrangement.Horizontal,
    onDone: () -> Unit,
) = Row(modifier, side) {
    for (act in acts) {
        Column(
            Modifier
                .width(ACT)
                .fillMaxHeight()
                .background(act.ground)
                .clickable(role = Role.Button) {
                    onDone()
                    act.work()
                },
            Arrangement.Center,
            Alignment.CenterHorizontally,
        ) {
            Symbol(act.icon, tint = act.ink)
            Text(
                stringResource(act.words),
                color = act.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.labelSmall,
            )
        }
    }
}

private val ACT = 80.dp
private val FAST = 400.dp
