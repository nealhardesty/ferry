package com.roadwaffle.ferry.ui.wide

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.edit
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import com.roadwaffle.ferry.ui.AcknowledgementsRoute
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.BrowseRoute
import com.roadwaffle.ferry.ui.ConnectionFormRoute
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.DriveAccountRoute
import com.roadwaffle.ferry.ui.DriveSetupRoute
import com.roadwaffle.ferry.ui.FolderRoute
import com.roadwaffle.ferry.ui.LicenceRoute
import com.roadwaffle.ferry.ui.NewSyncRoute
import com.roadwaffle.ferry.ui.NewVaultRoute
import com.roadwaffle.ferry.ui.RecentsRoute
import com.roadwaffle.ferry.ui.ReviewRoute
import com.roadwaffle.ferry.ui.SearchRoute
import com.roadwaffle.ferry.ui.SettingsRoute
import com.roadwaffle.ferry.ui.SyncListRoute
import com.roadwaffle.ferry.ui.SyncRoute
import com.roadwaffle.ferry.ui.SyncsRoute
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.git.AddRepositoryRoute
import com.roadwaffle.ferry.ui.git.GitHubSignInRoute
import com.roadwaffle.ferry.ui.git.GitSettingsRoute
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import kotlinx.serialization.Serializable

/** The bottom of the stack of short tasks: none is open. */
@Serializable data object NoTaskRoute

/** Which stack of screens a screen is in. */
enum class Area { MAIN, SECOND, TASK }

/** What the shell knows about one screen: the row that led to it, and whether a row shows it at once. */
data class Fact(
    val place: Place,
    val root: Boolean,
)

/**
 * The app around its screens (SPEC §16.1). There are three stacks of screens: the place that is shown;
 * a second folder beside it; and short tasks, which are a card over the rest in a wide window and a whole
 * screen in a narrow one. They stay the same stacks at every width, so folding and turning lose nothing.
 */
@Stable
class Shell(
    context: Context,
    private val main: NavHostController,
    private val secondStack: NavHostController,
    private val tasks: NavHostController,
    private val facts: MutableMap<String, Fact>,
    second: String?,
) {
    private val kept = context.getSharedPreferences("window", Context.MODE_PRIVATE)

    var sidebarOpen by mutableStateOf(kept.getBoolean(SIDEBAR, true))
        private set
    var syncsListed by mutableStateOf(kept.getBoolean(SYNCS, true))
        private set

    /** The folder the second pane began with; `null` with one pane. */
    var second by mutableStateOf(Place.of(second) as? Place.Folder)
        private set

    /** Written by the layout, read by everything that opens something. */
    var plan by mutableStateOf(WindowPlan(SidebarPlace.NONE, 0, twoPanes = false, card = false))

    val place = Navigator(main, Area.MAIN, this)
    val beside = Navigator(secondStack, Area.SECOND, this)
    val task = Navigator(tasks, Area.TASK, this)

    fun setSidebar(open: Boolean) {
        sidebarOpen = open
        kept.edit { putBoolean(SIDEBAR, open) }
    }

    fun listSyncs(listed: Boolean) {
        syncsListed = listed
        kept.edit { putBoolean(SYNCS, listed) }
    }

    fun fact(entry: NavBackStackEntry?): Fact? = entry?.let { facts[it.id] }

    /** Notes where a screen belongs the first time it is shown. */
    internal fun learn(
        controller: NavController,
        area: Area,
    ) {
        val entry = controller.currentBackStackEntry ?: return
        if (entry.id !in facts) {
            val above = controller.previousBackStackEntry
            val own =
                when {
                    entry.on<SyncRoute>() -> Place.Sync(entry.toRoute<SyncRoute>().id)
                    entry.on<SyncsRoute>() -> Place.Syncs
                    entry.on<RecentsRoute>() -> Place.Recents
                    entry.on<SettingsRoute>() || entry.on<BrowseRoute>() -> Place.Elsewhere
                    else -> null
                }
            val top = above == null || above.on<BrowseRoute>() || above.on<NoTaskRoute>()
            val folder = if (entry.on<FolderRoute>()) entry.toRoute<FolderRoute>() else null
            facts[entry.id] =
                Fact(
                    place =
                        own ?: folder?.takeIf { top }?.let { Place.Folder(it.locationId, it.path) }
                            ?: fact(above)?.place ?: Place.Elsewhere,
                    root = top || entry.on<SyncsRoute>() || entry.on<RecentsRoute>(),
                )
        }
        if (area == Area.MAIN) remember(entry)
    }

    /** The place on screen, for the next launch: the folder itself, however deep. */
    private fun remember(entry: NavBackStackEntry) {
        val now =
            if (entry.on<FolderRoute>()) {
                entry.toRoute<FolderRoute>().let { Place.Folder(it.locationId, it.path) }
            } else {
                fact(entry)?.place ?: return
            }
        if (now != Place.Elsewhere) kept.edit { putString(PLACE, now.text) }
    }

    /** What was on screen when Ferry was last left. */
    val last: Place? get() = Place.of(kept.getString(PLACE, null))

    /**
     * Shows what a row of the sidebar names, from any kind of screen, at its top. [again] is for the place
     * Ferry was left at: a task that is open stays, and a folder has those it is in above it.
     */
    fun show(
        to: Place,
        again: Boolean = false,
    ) {
        if (!again) closeTasks()
        if (plan.sidebar == SidebarPlace.OVER) setSidebar(false)
        when (to) {
            is Place.Folder -> {
                main.forget()
                val folders = if (again) crumbs(to.path) else listOf(to.path)
                folders.forEachIndexed { index, path ->
                    main.navigate(FolderRoute(to.locationId, path)) { if (index == 0) popUpTo(main.start) }
                }
                main.currentBackStackEntry?.let { facts[it.id] = Fact(to, root = folders.size == 1) }
            }

            Place.Recents -> {
                leave()
                main.navigate(RecentsRoute) { launchSingleTop = true }
            }

            Place.Syncs -> {
                leave()
                main.navigate(SyncsRoute) { launchSingleTop = true }
            }

            is Place.Sync -> {
                leave()
                // Over the list, which is where Back leads once the window is folded.
                main.navigate(SyncsRoute) { launchSingleTop = true }
                main.navigate(SyncRoute(to.id))
                main.currentBackStackEntry?.let { facts[it.id] = Fact(to, root = true) }
            }

            Place.Elsewhere -> {}
        }
    }

    /** Back to the folder that was shown before Syncs or Recents. */
    fun showBrowse() {
        closeTasks()
        if (isBrowsing()) return
        main.navigate(BrowseRoute) {
            popUpTo(main.start)
            launchSingleTop = true
            restoreState = true
        }
    }

    /** Goes away from what is shown. A folder is kept as it was, for [showBrowse]. */
    private fun leave() {
        val browsing = isBrowsing()
        if (browsing) main.forget()
        main.popBackStack(main.start, inclusive = false, saveState = browsing)
    }

    private fun isBrowsing() = fact(main.currentBackStackEntry)?.place is Place.Folder

    fun openSecond(at: Place.Folder) {
        second = at
        // Two folders side by side are what the width is for now.
        if (plan.sidebar == SidebarPlace.BESIDE) setSidebar(false)
    }

    fun closeSecond() {
        second = null
    }

    /** Settings is a place on a phone and a card beside the sidebar. */
    fun openSettings() {
        if (tasks.currentBackStackEntry?.on<SettingsRoute>() != true) tasks.navigate(SettingsRoute)
    }

    fun closeTasks() {
        if (tasks.currentBackStackEntry?.on<NoTaskRoute>() == false) {
            tasks.popBackStack<NoTaskRoute>(inclusive = false)
        }
    }

    /** Where a screen of one stack asks to go: it says what to show, and the shell where. */
    internal fun route(
        from: Navigator,
        to: Any,
    ): NavController? =
        when {
            from.area == Area.TASK && to.isPlace() -> {
                // A half-filled New Sync stays: it was only left to add a location, which its list now has.
                if (tasks.currentBackStackEntry?.on<NewSyncRoute>() == true) {
                    null
                } else {
                    closeTasks()
                    main
                }
            }

            from.area == Area.TASK || to.isTask() -> {
                tasks
            }

            from.area == Area.SECOND && to !is FolderRoute && to !is SearchRoute -> {
                main
            }

            else -> {
                from.controller
            }
        }

    companion object {
        private const val SIDEBAR = "sidebar"
        private const val SYNCS = "syncs"
        private const val PLACE = "place"

        private fun Any.isPlace() =
            this is FolderRoute || this is SyncRoute || this is SyncsRoute || this is RecentsRoute ||
                this is ReviewRoute || this is SyncListRoute || this is SearchRoute || this is RepositoryRoute

        /** What an iPad shows as a sheet, or over the whole app. */
        private fun Any.isTask() =
            this is AddLocationRoute || this is ConnectionFormRoute || this is ConnectionRoute ||
                this is NewSyncRoute || this is NewVaultRoute || this is UnlockVaultRoute || this is TransfersRoute ||
                this is DriveSetupRoute || this is DriveAccountRoute || this is AddRepositoryRoute ||
                this is GitHubSignInRoute || this is GitSettingsRoute ||
                this is ViewerRoute || this is AcknowledgementsRoute || this is LicenceRoute

        internal fun textsOf(facts: Map<String, Fact>): List<String> =
            facts.entries.flatMap { (id, fact) -> listOf(id, fact.place.text, fact.root.toString()) }

        internal fun factsOf(texts: List<String>): Map<String, Fact> =
            texts.chunked(3).associate { (id, place, root) ->
                id to Fact(Place.of(place) ?: Place.Elsewhere, root.toBoolean())
            }
    }
}

/** One stack of screens. A screen asks it to open something; where that opens is the shell's to say. */
class Navigator(
    val controller: NavHostController,
    val area: Area,
    private val shell: Shell,
) {
    fun navigate(
        route: Any,
        options: androidx.navigation.NavOptionsBuilder.() -> Unit = {},
    ) {
        val to = shell.route(this, route) ?: return
        // From a card, a place replaces what is shown, as from the sidebar.
        if (area == Area.TASK && to != controller && route is FolderRoute) {
            return shell.show(Place.Folder(route.locationId, route.path))
        }
        if (area == Area.TASK && to != controller && route is SyncRoute) return shell.show(Place.Sync(route.id))
        to.navigate(route, options)
    }

    /** The first screen of a stack stays: without it nothing could be opened there any more. */
    fun popBackStack(): Boolean = controller.previousBackStackEntry != null && controller.popBackStack()

    /** Closes a screen that has done its work, unless the person has closed it already. */
    fun close(screen: NavBackStackEntry): Boolean =
        controller.currentBackStackEntry?.id == screen.id && popBackStack()

    /** Leaves the folders of a place that was removed. */
    fun leaveRemoved() = if (area == Area.SECOND) shell.closeSecond() else toTop()

    fun popBackStack(
        route: Any,
        inclusive: Boolean,
    ): Boolean = controller.popBackStack(route, inclusive)

    /** Back to the top of this stack, or to what a card covers. */
    fun toTop() {
        if (area == Area.TASK) shell.closeTasks() else controller.popBackStack(controller.start, inclusive = false)
    }
}

internal inline fun <reified T : Any> NavBackStackEntry.on(): Boolean = destination.hasRoute(T::class)

private val NavController.start: Int get() = graph.findStartDestination().id

/** Forgets a folder that was kept when it was left. */
private fun NavController.forget() {
    clearBackStack<BrowseRoute>()
}

val LocalShell = staticCompositionLocalOf<Shell> { error("There is no shell here") }

@Composable
fun rememberShell(): Shell {
    val context = LocalContext.current
    val main = rememberNavController()
    val second = rememberNavController()
    val tasks = rememberNavController()
    val facts =
        rememberSaveable(
            saver =
                listSaver<MutableMap<String, Fact>, String>(
                    save = { Shell.textsOf(it) },
                    restore = { mutableStateMapOf<String, Fact>().apply { putAll(Shell.factsOf(it)) } },
                ),
        ) { mutableStateMapOf() }
    var secondAt by rememberSaveable { mutableStateOf<String?>(null) }
    val shell = remember { Shell(context, main, second, tasks, facts, secondAt) }
    LaunchedEffect(shell.second) { secondAt = shell.second?.text }
    DisposableEffect(shell) {
        val stacks = listOf(shell.place, shell.beside, shell.task)
        val listeners =
            stacks.map { stack ->
                NavController.OnDestinationChangedListener { controller, _, _ -> shell.learn(controller, stack.area) }
            }
        stacks.zip(listeners).forEach { (stack, listener) ->
            stack.controller.addOnDestinationChangedListener(listener)
        }
        onDispose {
            stacks.zip(listeners).forEach { (stack, listener) ->
                stack.controller.removeOnDestinationChangedListener(listener)
            }
        }
    }
    return shell
}
