package com.roadwaffle.ferry.ui.wide

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContentScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavGraphBuilder
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton
import androidx.navigation.compose.composable as screen

/** What the start of a screen's own bar holds, besides the screen's title. */
@Immutable
data class BarStart(
    /** Nothing is above this screen: a row of the sidebar shows it at once. */
    val root: Boolean = false,
    /** The first screen of a card, which is closed and not gone back from. */
    val closes: Boolean = false,
    /** Brings the sidebar back while it is closed. */
    val onSidebar: (() -> Unit)? = null,
    /** Closes this one of two panes. */
    val onClosePane: (() -> Unit)? = null,
    /** Brings back the pane that waits behind this one. */
    val onBoth: (() -> Unit)? = null,
)

val LocalBarStart = compositionLocalOf { BarStart() }

/** The width of the screen this is drawn in, which beside a sidebar is not the window's. */
val LocalPaneWidth = compositionLocalOf { 0.dp }

/** Which stack a screen is in; `null` for the window around them. */
val LocalArea = staticCompositionLocalOf<Area?> { null }

/** The start of a bar: the sidebar's button while it is closed, then Back or Close where there is one. */
@Composable
fun BarButtons(
    /** `null` where a tab begins. */
    onBack: (() -> Unit)?,
    /** A step inside a screen, which always leads back to it. */
    inner: Boolean = false,
) {
    val bar = LocalBarStart.current
    Row {
        bar.onSidebar?.let { SymbolButton(R.drawable.ic_dock_to_right, R.string.sidebar_show, onClick = it) }
        bar.onBoth?.let { SymbolButton(R.drawable.ic_close_fullscreen, R.string.pane_both, onClick = it) }
        when {
            onBack == null && bar.closes -> {
                CloseTask()
            }

            onBack == null -> {
                bar.onClosePane?.let {
                    SymbolButton(
                        R.drawable.ic_close,
                        R.string.pane_close,
                        onClick = it,
                    )
                }
            }

            inner || !bar.root -> {
                SymbolButton(R.drawable.ic_arrow_back, R.string.back, onClick = onBack)
            }

            bar.closes -> {
                SymbolButton(R.drawable.ic_close, R.string.close, onClick = onBack)
            }

            bar.onClosePane != null -> {
                SymbolButton(R.drawable.ic_close, R.string.pane_close, onClick = bar.onClosePane)
            }
        }
    }
}

@Composable
private fun CloseTask() {
    val shell = LocalShell.current
    SymbolButton(R.drawable.ic_close, R.string.close) { shell.closeTasks() }
}

/** The room beside text and forms, so that a line is never wider than it can be read. */
@Composable
fun readable(widest: Dp = READABLE): PaddingValues =
    PaddingValues(horizontal = ((LocalPaneWidth.current - widest) / 2).coerceAtLeast(0.dp))

private val READABLE = 680.dp

/**
 * A screen of the app. It takes the place of navigation's own function of this name, and tells the screen
 * where it is: what its bar begins with, how wide it is, and where the system's Back leads.
 */
inline fun <reified T : Any> NavGraphBuilder.composable(
    noinline content: @Composable AnimatedContentScope.(NavBackStackEntry) -> Unit,
) = screen<T> { entry -> Placed(entry) { content(entry) } }

@Composable
fun Placed(
    entry: NavBackStackEntry,
    content: @Composable () -> Unit,
) {
    val shell = LocalShell.current
    val area = LocalArea.current ?: Area.MAIN
    val plan = shell.plan
    val root = shell.fact(entry)?.root == true
    val activity = LocalActivity.current
    val bar =
        when (area) {
            Area.TASK -> {
                BarStart(root = root && plan.card, closes = plan.card)
            }

            Area.MAIN, Area.SECOND -> {
                val waits = shell.two && shell.arrangement == Arrangement.ONE
                BarStart(
                    root = root && plan.wide,
                    // The sidebar is there once, and so is its button: in the pane it stands beside.
                    onSidebar =
                        if (plan.sidebar == SidebarPlace.CLOSED && !shell.immersed &&
                            (waits || shell.panes.first() == area)
                        ) {
                            { shell.setSidebar(true) }
                        } else {
                            null
                        },
                    onClosePane = if (shell.two && !waits) ({ shell.close(area) }) else null,
                    onBoth =
                        when {
                            !waits -> null
                            shell.enlarged -> ({ shell.enlarge(false) })
                            else -> shell::useOther
                        },
                )
            }
        }
    // What the sidebar shows has nothing above it: Back leaves Ferry from a folder, and returns to the folder
    // from anything else, as it does from a tab on a phone. These are here at every width, and only enabled in
    // a wide window: one that came with unfolding would go before the screen's own, such as a selection's.
    BackHandler(plan.wide && area != Area.TASK && root) {
        if (shell.fact(entry)?.place is Place.Folder) activity?.moveTaskToBack(true) else shell.showBrowse(area)
    }
    BackHandler(plan.wide && area == Area.TASK) { shell.task.popBackStack() }
    BoxWithConstraints {
        CompositionLocalProvider(LocalBarStart provides bar, LocalPaneWidth provides maxWidth, content = content)
    }
}
