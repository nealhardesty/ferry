package com.roadwaffle.ferry.ui.wide

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavGraphBuilder
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.currentBackStackEntryAsState
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.BrowseRoute
import com.roadwaffle.ferry.ui.SettingsRoute
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.transfers.TransferStrip
import androidx.compose.ui.layout.Layout as Measured
import androidx.navigation.compose.composable as screen

/**
 * The window (SPEC §16.1): the sidebar where it fits, what it shows beside it, a second folder beside that,
 * and short tasks over them. On a phone the same with [tabs] at the foot. The stack of screens stands at one
 * place in this function whatever the width, so that folding a phone neither closes nor scrolls anything.
 */
@Composable
fun Layout(
    ferry: Ferry,
    shell: Shell,
    /** What a phone has at the foot; `null` where a screen has the whole height. */
    tabs: (@Composable () -> Unit)?,
    /** What stands at the foot of a phone's folder now and then, where there are no tabs. */
    strips: (@Composable () -> Unit)?,
    screens: NavGraphBuilder.(Navigator) -> Unit,
) {
    val fold = rememberFold()
    val size = LocalWindowInfo.current.containerSize
    val density = LocalDensity.current
    val width = with(density) { size.width.toDp() }
    val height = with(density) { size.height.toDp() }
    shell.tall = height > width
    val split = PanePlan.arrangement(width.value.toInt(), height.value.toInt(), shell.split)
    val plan =
        WindowPlan.of(
            width.value.toInt(),
            height.value.toInt(),
            shell.sidebarOpen,
            wantsTwo = shell.two && !shell.enlarged && split == Arrangement.SIDE,
            fold,
            shell.sidebarCalled,
        )
    shell.plan = plan
    val entry by shell.place.controller.currentBackStackEntryAsState()
    val immersed = (entry?.on<ViewerRoute>() == true || shell.filled == shell.active) && (!shell.two || shell.enlarged)
    SideEffect { shell.immersed = immersed }
    // Turned or folded, it does not come back by itself.
    LaunchedEffect(plan.cramped) { shell.dismissSidebar() }
    val task by shell.task.controller.currentBackStackEntryAsState()
    val isTask = task?.on<NoTaskRoute>() == false
    val drops = remember(shell) { Drops(shell) }
    var foot by remember { mutableIntStateOf(0) }
    CompositionLocalProvider(
        LocalShell provides shell,
        LocalFold provides fold,
        LocalPaneWidth provides width,
        LocalNavigator provides shell.task,
        LocalDrops provides drops,
    ) {
        Box(Modifier.fillMaxSize().dropsLand(ferry, drops)) {
            Row(Modifier.fillMaxSize().covered(isTask)) {
                AnimatedVisibility(
                    plan.sidebar == SidebarPlace.BESIDE && !immersed,
                    enter = expandHorizontally(tween(SLIDE_MS), Alignment.End) + fadeIn(tween(SLIDE_MS)),
                    exit = shrinkHorizontally(tween(SLIDE_MS), Alignment.End) + fadeOut(tween(SLIDE_MS)),
                ) { Sidebar(ferry, Modifier.width(plan.sidebarWidth.dp)) }
                Column(
                    Modifier
                        .weight(1f)
                        .then(
                            if (plan.sidebar == SidebarPlace.BESIDE && !immersed) {
                                Modifier.consumeWindowInsets(WindowInsets.safeDrawing.only(WindowInsetsSides.Start))
                            } else {
                                Modifier
                            },
                        ).windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal)),
                ) {
                    Panes(
                        shell,
                        // A sidebar that ends at the fold has parted the window already.
                        if (plan.sidebar == SidebarPlace.BESIDE && fold?.upright == true) null else fold,
                        covered = isTask,
                        Modifier.weight(1f).then(
                            if (plan.wide || immersed) {
                                Modifier
                            } else if (tabs != null) {
                                // The tabs stand on the system's bar.
                                Modifier.consumeWindowInsets(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom))
                            } else if (strips != null) {
                                // As much of the system's bar as they cover by now: the list does not jump as they come.
                                Modifier.consumeWindowInsets(PaddingValues(bottom = with(density) { foot.toDp() }))
                            } else {
                                Modifier
                            },
                        ),
                        name = { shell.nameOf(ferry, it) },
                    ) { Stack(it, BrowseRoute, screens) }
                    if (immersed) return@Column
                    if (plan.sidebar == SidebarPlace.CLOSED) {
                        TransferStrip(ferry, Modifier.navigationBarsPadding()) { shell.task.navigate(TransfersRoute) }
                        StatusStrip(ferry, StripStyle.PILL, Modifier.navigationBarsPadding())
                    } else if (plan.sidebar == SidebarPlace.NONE) {
                        tabs?.invoke()
                        if (tabs == null && strips != null) Foot({ foot = it }, strips)
                    }
                }
            }
            Over(ferry, shell, plan)
            Tasks(shell, isTask, screens)
        }
        Beginning(ferry, shell, plan, isTask)
        ShellKeys(shell, plan)
        SideEffect {
            Key.held = isTask
            Key.pane = shell.active
        }
    }
}

private const val SLIDE_MS = 220

/** Strips that stand on the system's bar, and take its height only with their own. */
@Composable
private fun Foot(
    onHeight: (Int) -> Unit,
    strips: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val bar = WindowInsets.navigationBars.getBottom(density)
    Measured(
        { Column { strips() } },
        Modifier.background(MaterialTheme.colorScheme.surface),
    ) { inside, constraints ->
        val own = inside.single().measure(constraints)
        // A strip that comes lifts itself over the bar as it grows.
        val under = minOf(bar, own.height)
        val height = own.height + under
        onHeight(height)
        layout(own.width, height) { own.place(0, 0) }
    }
    DisposableEffect(Unit) { onDispose { onHeight(0) } }
}

@Composable
private fun Stack(
    navigator: Navigator,
    start: Any,
    screens: NavGraphBuilder.(Navigator) -> Unit,
) = CompositionLocalProvider(LocalArea provides navigator.area, LocalNavigator provides navigator) {
    NavHost(
        navigator.controller,
        startDestination = start,
        enterTransition = { fadeIn(tween(SWITCH_MS)) },
        exitTransition = { fadeOut(tween(SWITCH_MS)) },
    ) { screens(navigator) }
}

private const val SWITCH_MS = 180

/** Short tasks, over everything. */
@Composable
private fun Tasks(
    shell: Shell,
    shown: Boolean,
    screens: NavGraphBuilder.(Navigator) -> Unit,
) {
    Card(shown, shell::closeTasks) {
        Stack(shell.task, NoTaskRoute) { navigator ->
            screen<NoTaskRoute> {}
            screens(navigator)
        }
    }
}

/** The sidebar over two folders that already take the width. */
@Composable
private fun Over(
    ferry: Ferry,
    shell: Shell,
    plan: WindowPlan,
) {
    val shown = plan.sidebar == SidebarPlace.OVER
    AnimatedVisibility(shown, enter = fadeIn(), exit = fadeOut()) {
        Box(
            Modifier
                .fillMaxSize()
                .background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.4f))
                .pointerInput(Unit) { detectTapGestures { shell.setSidebar(false) } },
        )
    }
    AnimatedVisibility(shown, enter = slideInHorizontally { -it }, exit = slideOutHorizontally { -it }) {
        Sidebar(ferry, Modifier.width(plan.sidebarWidth.dp))
    }
}

/** Out of reach of keys and screen readers while a card is over it. */
private fun Modifier.covered(covered: Boolean): Modifier =
    focusProperties { onEnter = { if (covered) cancelFocusChange() } }
        .focusGroup()
        .then(if (covered) Modifier.clearAndSetSemantics {} else Modifier)

/**
 * What a wide window shows before anything was chosen: what it showed last, or else the first location. Two
 * panes on a phone come back as they were too, since somebody arranged them.
 */
@Composable
private fun Beginning(
    ferry: Ferry,
    shell: Shell,
    plan: WindowPlan,
    isTask: Boolean,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    LaunchedEffect(places) { if (places.loaded) shell.know(places) }
    for (area in shell.panes) {
        key(area) {
            val entry by shell.pane(area).controller.currentBackStackEntryAsState()
            var begun by rememberSaveable { mutableStateOf(false) }
            LaunchedEffect(plan.wide, entry?.id, places.listed.size, syncs.loaded, isTask) {
                val now = entry ?: return@LaunchedEffect
                if (plan.wide && now.on<SettingsRoute>()) {
                    // A page opened from it covers it, and goes back to it: it is moved once that page is closed.
                    if (isTask) return@LaunchedEffect
                    shell.pane(area).toTop()
                    shell.openSettings()
                    return@LaunchedEffect
                }
                if (shell.isBeginning(area) || !places.loaded || !syncs.loaded) return@LaunchedEffect
                val first = !begun
                begun = true
                // A phone opens where it was left too, with Browse behind it, and goes nowhere by itself after that.
                if (!now.on<BrowseRoute>() || (!plan.wide && !first)) return@LaunchedEffect
                if (Destination.pending.value != null) return@LaunchedEffect
                val there = syncs.syncs.map { it.sync.id }.toSet()
                val to =
                    shell.last(area)?.takeIf { it.isThere(places, there) }
                        ?: places.listed
                            .firstOrNull()
                            ?.takeIf { plan.wide }
                            ?.let { Place.Folder(it.id, "") }
                        ?: return@LaunchedEffect
                // A task that is open stays: this is only what is behind it.
                shell.show(to, area, again = true)
            }
        }
    }
}

/** Browse with nothing chosen, beside the sidebar, which is where its lists are. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NothingChosen() {
    val shell = LocalShell.current
    Scaffold(topBar = { TopAppBar(title = {}, navigationIcon = { BarButtons(onBack = null) }) }) { padding ->
        EmptyState(
            R.drawable.ic_folder_open,
            stringResource(R.string.sidebar_choose),
            stringResource(R.string.sidebar_choose_advice),
            Modifier.consumeWindowInsets(padding),
            action = if (shell.plan.sidebar == SidebarPlace.CLOSED) stringResource(R.string.sidebar_show) else null,
        ) { shell.setSidebar(true) }
    }
}

@Composable
private fun ShellKeys(
    shell: Shell,
    plan: WindowPlan,
) {
    OnKey(Key.SIDEBAR, plan.wide) { shell.setSidebar(!plan.sidebarShown) }
    OnKey(Key.BROWSE, plan.wide) { shell.showBrowse() }
    OnKey(Key.SYNCS, plan.wide) { shell.show(Place.Syncs) }
    OnKey(Key.RECENTS, plan.wide) { shell.show(Place.Recents) }
    OnKey(
        Key.TWO_PANES,
    ) { if (shell.two) shell.other(shell.active)?.let(shell::close) else shell.openOther(shell.active) }
    OnKey(Key.TRANSFERS) { shell.task.navigate(TransfersRoute) { launchSingleTop = true } }
    OnKey(Key.OTHER_PANE, shell.two) { shell.useOther() }
    OnKey(Key.ENLARGE, shell.two) { shell.enlarge(!shell.enlarged) }
}
