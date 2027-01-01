package com.roadwaffle.ferry.ui.wide

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.navigationevent.compose.LocalNavigationEventDispatcherOwner
import androidx.navigationevent.compose.rememberNavigationEventDispatcherOwner
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton

/**
 * One or two panes in the room there is (SPEC §16.1). Each stands at one place in this function, whatever its
 * side, its size and the way they are arranged: swapping, turning and enlarging move a pane and never make it
 * anew, so a film plays on and a list stays where it was. A pane that waits is kept too, and only not drawn.
 */
@Composable
fun Panes(
    shell: Shell,
    /** The fold, measured from where the panes begin. */
    fold: Fold?,
    /** Whether a task covers them: Back is then the task's. */
    covered: Boolean,
    modifier: Modifier = Modifier,
    /** What a pane shows, in a few words. */
    name: @Composable (Area) -> String,
    stack: @Composable (Navigator) -> Unit,
) = Column(modifier) {
    val waiting = shell.other(shell.active)?.takeIf { shell.arrangement == Arrangement.ONE }
    Both(
        shell,
        fold,
        covered,
        // The row's own height counts as the panes': else they would not come back where they only just fit.
        spare = if (waiting != null) WAITING else 0.dp,
        Modifier.weight(1f).then(
            if (waiting != null) {
                Modifier
                    .consumeWindowInsets(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))
                    .consumeWindowInsets(PaddingValues(bottom = WAITING))
            } else {
                Modifier
            },
        ),
        stack,
    )
    if (waiting != null) Waiting(shell, waiting, name(waiting))
}

/** The pane that waits behind the one in use: named at the foot, one tap from being back. */
@Composable
private fun Waiting(
    shell: Shell,
    area: Area,
    name: String,
) = Row(
    Modifier
        .fillMaxWidth()
        .background(MaterialTheme.colorScheme.surfaceContainerHigh)
        .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))
        .height(WAITING)
        .clickable {
            // Where there is no room for both, it takes the place of the other.
            if (shell.enlarged) shell.enlarge(false) else shell.activate(area)
        }.testTag("pane-waits"),
    verticalAlignment = Alignment.CenterVertically,
) {
    Symbol(
        R.drawable.ic_close_fullscreen,
        Modifier.padding(horizontal = 16.dp),
        description = stringResource(R.string.pane_both),
    )
    Text(name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
    SymbolButton(R.drawable.ic_close, R.string.pane_close) { shell.close(area) }
}

private val WAITING = 48.dp

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Both(
    shell: Shell,
    fold: Fold?,
    covered: Boolean,
    spare: Dp,
    modifier: Modifier,
    stack: @Composable (Navigator) -> Unit,
) = BoxWithConstraints(modifier) {
    val density = LocalDensity.current
    val width = maxWidth.value.toInt()
    val height = (maxHeight + spare).value.toInt()
    // Where the keyboard is going to be, not where it is on its way: the panes change once.
    val keyboard = with(density) { WindowInsets.imeAnimationTarget.getBottom(density).toDp() }.value.toInt()
    val way = PanePlan.arrangement(width, height, shell.split)
    val plan =
        when {
            !shell.two || shell.enlarged -> {
                PanePlan.One
            }

            // What is typed into has the room that the keyboard leaves.
            way == Arrangement.STACKED && height - keyboard < PanePlan.LOWEST * 2 + PanePlan.DIVIDER -> {
                PanePlan.One
            }

            else -> {
                PanePlan.of(width, height, shell.split, shell.share(way), fold)
            }
        }
    SideEffect { shell.arrangement = plan.arrangement }
    val both = plan.arrangement != Arrangement.ONE
    Layout(
        content = {
            for (area in listOf(Area.MAIN, Area.SECOND)) {
                if (area !in shell.panes) continue
                key(area) {
                    Pane(
                        shell,
                        area,
                        shown = both || area == shell.active,
                        plan.arrangement,
                        covered,
                        Modifier.layoutId(area),
                    ) { stack(shell.pane(area)) }
                }
            }
            if (both) {
                Divider(
                    shell,
                    plan,
                    if (plan.arrangement ==
                        Arrangement.SIDE
                    ) {
                        width
                    } else {
                        height
                    },
                    Modifier.layoutId(DIVIDES),
                )
            }
        },
        Modifier.fillMaxSize(),
    ) { parts, room ->
        fun part(id: Any): Measurable? = parts.firstOrNull { it.layoutId == id }
        if (!both) {
            val one = part(shell.active)?.measure(room)
            return@Layout layout(room.maxWidth, room.maxHeight) { one?.place(0, 0) }
        }
        val side = plan.arrangement == Arrangement.SIDE
        val whole = if (side) room.maxWidth else room.maxHeight
        val line = PanePlan.DIVIDER.dp.roundToPx()
        val first =
            plan.first.dp
                .roundToPx()
                .coerceIn(0, whole - line)

        fun sized(along: Int) =
            if (side) Constraints.fixed(along, room.maxHeight) else Constraints.fixed(room.maxWidth, along)
        val one = part(shell.panes.first())?.measure(sized(first))
        // It is thin to look at and wide to take hold of, so it lies over the edges of both.
        val grip = GRIP.roundToPx()
        val divider = part(DIVIDES)?.measure(sized(grip))
        val other = part(shell.panes.last())?.measure(sized(whole - line - first))
        layout(room.maxWidth, room.maxHeight) {
            fun at(along: Int) = if (side) along to 0 else 0 to along
            at(0).let { (x, y) -> one?.placeRelative(x, y) }
            at(first + line).let { (x, y) -> other?.placeRelative(x, y) }
            at(first + (line - grip) / 2).let { (x, y) -> divider?.placeRelative(x, y) }
        }
    }
}

private const val DIVIDES = "divider"
private val GRIP = 28.dp

/** A whole Ferry: its own stack, its own Back, and the keyboard and the sidebar while it is the one in use. */
@Composable
private fun Pane(
    shell: Shell,
    area: Area,
    shown: Boolean,
    arrangement: Arrangement,
    covered: Boolean,
    modifier: Modifier,
    content: @Composable () -> Unit,
) {
    val active = shell.active == area
    val isFirst = shell.panes.first() == area
    // Back belongs to the pane in use. The other's ways back are kept and do not answer.
    val back =
        rememberNavigationEventDispatcherOwner(
            enabled = active && !covered,
            LocalNavigationEventDispatcherOwner.current,
        )
    DisposableEffect(back) {
        shell.backs[area] = back.navigationEventDispatcher
        onDispose { shell.backs.remove(area) }
    }
    val title = if (shell.two) stringResource(if (isFirst) R.string.pane_first else R.string.pane_second) else null
    Box(
        modifier
            .testTag("pane-${area.name}")
            .semantics {
                isTraversalGroup = true
                if (title != null && shown) paneTitle = title
            }.onFocusChanged { if (it.hasFocus) shell.activate(area) }
            .focusGroup()
            // Before what is touched hears of it, so that it already works in the pane in use.
            .pointerInput(area) {
                awaitPointerEventScope {
                    while (true) {
                        if (awaitPointerEvent(PointerEventPass.Initial).type ==
                            PointerEventType.Press
                        ) {
                            shell.activate(area)
                        }
                    }
                }
            }.inner(arrangement, isFirst),
    ) {
        CompositionLocalProvider(LocalNavigationEventDispatcherOwner provides back) { content() }
        if (active && arrangement != Arrangement.ONE) {
            Box(
                Modifier
                    .align(Alignment.TopCenter)
                    .windowInsetsPadding(WindowInsets.statusBars)
                    .fillMaxWidth()
                    .height(3.dp)
                    .background(MaterialTheme.colorScheme.primary)
                    .testTag("pane-in-use"),
            )
        }
    }
    LaunchedEffect(area) { shell.begin(area) }
}

/** The system's bars are at the window's edges, not between two panes. */
@Composable
private fun Modifier.inner(
    arrangement: Arrangement,
    isFirst: Boolean,
): Modifier {
    val side =
        when (arrangement) {
            Arrangement.ONE -> return this
            Arrangement.SIDE -> if (isFirst) WindowInsetsSides.End else WindowInsetsSides.Start
            Arrangement.STACKED -> if (isFirst) WindowInsetsSides.Bottom else WindowInsetsSides.Top
        }
    return consumeWindowInsets(WindowInsets.safeDrawing.only(side))
}

/** Drags to give one pane more room; a tap opens what can be done with the two. */
@Composable
private fun Divider(
    shell: Shell,
    plan: PanePlan,
    /** The room both share, in dp. */
    whole: Int,
    modifier: Modifier,
) {
    val side = plan.arrangement == Arrangement.SIDE
    val density = LocalDensity.current
    val rightToLeft = LocalLayoutDirection.current == LayoutDirection.Rtl
    val stands by rememberUpdatedState(plan.first)
    var placed by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var menu by remember { mutableStateOf(false) }
    val words = stringResource(R.string.pane_divider)

    fun move(
        first: Float,
        done: Boolean,
    ) = shell.setShare(plan.arrangement, PanePlan.share(first, whole.toFloat()), done)
    Box(
        modifier
            .fillMaxSize()
            .onPlaced { placed = it }
            .pointerInput(plan.arrangement, whole, rightToLeft) {
                // Where the finger is in the window: the line moves under it, so nothing is counted from the line.
                fun along(change: PointerInputChange): Float {
                    val at = placed?.takeIf { it.isAttached }?.localToWindow(change.position) ?: change.position
                    return (
                        if (!side) {
                            at.y
                        } else if (rightToLeft) {
                            -at.x
                        } else {
                            at.x
                        }
                    ) / density.density
                }
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    // From where it stands, which may be the fold or a limit and not the share that is kept, and
                    // from where the finger came down: what it moved before this was a drag counts too.
                    val from = stands - along(down)
                    var last = awaitTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
                    while (last != null) {
                        val at = from + along(last)
                        val ends = !last.pressed
                        move(if (ends) at.coerceIn(0f, whole.toFloat()) else at, done = ends)
                        last.consume()
                        if (ends) break
                        last = awaitPointerEvent().changes.firstOrNull { it.id == down.id }
                    }
                }
            }.pointerInput(plan.arrangement, whole) {
                detectTapGestures(
                    onDoubleTap = { move((whole - PanePlan.DIVIDER) / 2f, done = true) },
                    onTap = { menu = true },
                )
            }.testTag("divider")
            .semantics {
                contentDescription = words
                progressBarRangeInfo =
                    ProgressBarRangeInfo(PanePlan.share(plan.first.toFloat(), whole.toFloat()), 0f..1f)
                setProgress {
                    shell.setShare(plan.arrangement, it, done = true)
                    true
                }
                onClick {
                    menu = true
                    true
                }
            },
        Alignment.Center,
    ) {
        val thin = PanePlan.DIVIDER.dp
        Box(
            Modifier
                .then(if (side) Modifier.fillMaxHeight().width(thin) else Modifier.fillMaxWidth().height(thin))
                .background(MaterialTheme.colorScheme.surfaceContainerHigh),
        )
        Box(
            Modifier
                .then(if (side) Modifier.size(4.dp, 48.dp) else Modifier.size(48.dp, 4.dp))
                .background(MaterialTheme.colorScheme.outline, CircleShape),
        )
        PaneMenu(shell, menu) { menu = false }
    }
}

/** What can be done with two panes, wherever it is asked for. */
@Composable
fun PaneMenu(
    shell: Shell,
    shown: Boolean,
    onDismiss: () -> Unit,
) = DropdownMenu(shown, onDismiss) {
    @Composable
    fun Entry(
        words: Int,
        icon: Int,
        work: () -> Unit,
    ) = DropdownMenuItem(
        text = { Text(stringResource(words)) },
        leadingIcon = { Symbol(icon) },
        onClick = {
            onDismiss()
            work()
        },
    )
    val side = shell.arrangement == Arrangement.SIDE
    Entry(R.string.pane_swap, if (side) R.drawable.ic_swap_horiz else R.drawable.ic_swap_vert, shell::swap)
    Entry(R.string.pane_enlarge, R.drawable.ic_open_in_full) { shell.enlarge(true) }
    HorizontalDivider()
    listOf(
        Triple(Split.AUTO, R.string.pane_auto, R.drawable.ic_splitscreen_auto),
        Triple(Split.SIDE, R.string.pane_side, R.drawable.ic_splitscreen_side),
        Triple(Split.STACKED, R.string.pane_stacked, R.drawable.ic_splitscreen_stacked),
    ).forEach { (split, words, icon) ->
        DropdownMenuItem(
            text = { Text(stringResource(words)) },
            leadingIcon = { Symbol(icon) },
            trailingIcon =
                if (shell.split ==
                    split
                ) {
                    ({ Symbol(R.drawable.ic_check, description = stringResource(R.string.chosen)) })
                } else {
                    null
                },
            onClick = {
                onDismiss()
                shell.choose(split)
            },
        )
    }
    HorizontalDivider()
    Entry(R.string.pane_one, R.drawable.ic_close) { shell.other(shell.active)?.let(shell::close) }
}
