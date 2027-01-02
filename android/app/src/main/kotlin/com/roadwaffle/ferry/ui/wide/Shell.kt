package com.roadwaffle.ferry.ui.wide

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.navigationevent.NavigationEventDispatcher
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.ui.AcknowledgementsRoute
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.AllSyncsRoute
import com.roadwaffle.ferry.ui.BrowseRoute
import com.roadwaffle.ferry.ui.ConflictRoute
import com.roadwaffle.ferry.ui.ConnectionFormRoute
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.DriveAccountRoute
import com.roadwaffle.ferry.ui.DriveSetupRoute
import com.roadwaffle.ferry.ui.FolderRoute
import com.roadwaffle.ferry.ui.LicenceRoute
import com.roadwaffle.ferry.ui.NewSyncRoute
import com.roadwaffle.ferry.ui.NewVaultRoute
import com.roadwaffle.ferry.ui.PinRoute
import com.roadwaffle.ferry.ui.QuickSyncRoute
import com.roadwaffle.ferry.ui.RecentsRoute
import com.roadwaffle.ferry.ui.ReviewRoute
import com.roadwaffle.ferry.ui.RunRoute
import com.roadwaffle.ferry.ui.SearchRoute
import com.roadwaffle.ferry.ui.SecurityRoute
import com.roadwaffle.ferry.ui.SettingsRoute
import com.roadwaffle.ferry.ui.SyncListRoute
import com.roadwaffle.ferry.ui.SyncRoute
import com.roadwaffle.ferry.ui.SyncsRoute
import com.roadwaffle.ferry.ui.TransferRoute
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.VaultSettingsRoute
import com.roadwaffle.ferry.ui.ViewerRoute
import com.roadwaffle.ferry.ui.git.AddRepositoryRoute
import com.roadwaffle.ferry.ui.git.GitHubSignInRoute
import com.roadwaffle.ferry.ui.git.GitSettingsRoute
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import com.roadwaffle.ferry.ui.help.HelpPageRoute
import com.roadwaffle.ferry.ui.help.HelpRoute
import com.roadwaffle.ferry.ui.places.LocationRoute
import com.roadwaffle.ferry.ui.places.PlacesRoute
import com.roadwaffle.ferry.ui.settings.AboutRoute
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.ItemPlace

/** The bottom of the stack of short tasks: none is open. */
@Serializable data object NoTaskRoute

/** Which stack of screens a screen is in. */
enum class Area { MAIN, SECOND, TASK }

/** What the shell knows about one screen: the row that led to it, and whether a row shows it at once. */
data class Fact(
    val place: Place,
    val root: Boolean,
)

/** What a pane shows as soon as it is there: a folder, and what was opened from it. */
private data class Opening(
    val folder: Place.Folder?,
    val then: Any?,
)

/**
 * The app around its screens (SPEC §16.1). There are three stacks of screens: one for each of two panes, and
 * short tasks over them. Each pane is a whole Ferry: whatever is opened in it stays in it, with a way back of
 * its own. The sidebar, or a phone's bar, is there once and works on the pane in use. The stacks are the same
 * at every width, so folding, turning, swapping and enlarging lose nothing.
 */
@Stable
class Shell(
    context: Context,
    private val main: NavHostController,
    private val secondStack: NavHostController,
    private val tasks: NavHostController,
    private val facts: MutableMap<String, Fact>,
) {
    private val kept = context.getSharedPreferences("window", Context.MODE_PRIVATE)

    var sidebarOpen by mutableStateOf(kept.getBoolean(SIDEBAR, true))
        private set
    var sidebarCalled by mutableStateOf(false)
        private set
    var syncsListed by mutableStateOf(kept.getBoolean(SYNCS, true))
        private set

    /** The panes there are, in the order they stand: one or two. */
    var panes by mutableStateOf(panesOf(kept.getString(PANES, null)))
        private set
    val two: Boolean get() = panes.size == 2

    /** The pane in use: the sidebar, the keyboard and Back work on it. */
    var active by mutableStateOf(panes.first())
        private set

    /** The pane in use has all the room, and the other waits as it is. */
    var enlarged by mutableStateOf(false)
        private set

    /** Written by the layout, read by everything that opens something. */
    var plan by mutableStateOf(WindowPlan(SidebarPlace.NONE, 0, twoPanes = false, card = false))
    var arrangement by mutableStateOf(Arrangement.ONE)

    /** A window higher than it is wide. The way two panes stand is remembered for each kind. */
    var tall by mutableStateOf(true)

    /** A file has the whole window: with one pane there is no sidebar beside it. */
    var immersed by mutableStateOf(false)

    /** The pane where a slideshow has asked for all the room, as a file that is looked at does. */
    var filled by mutableStateOf<Area?>(null)

    /** A file that is to be seen in its folder, and the pane that folder opens in. The folder takes it from here. */
    var sought by mutableStateOf<Pair<Area, ItemPlace>?>(null)

    private val splits = mutableStateMapOf<Boolean, Split>()
    private val shares = mutableStateMapOf<Arrangement, Float>()
    private val openings = mutableMapOf<Area, Opening>()

    private val first = Navigator(main, Area.MAIN, this)
    private val beside = Navigator(secondStack, Area.SECOND, this)
    val task = Navigator(tasks, Area.TASK, this)

    /** The stack of the pane in use. */
    val place: Navigator get() = pane(active)

    fun pane(area: Area): Navigator =
        when (area) {
            Area.MAIN -> first
            Area.SECOND -> beside
            Area.TASK -> task
        }

    val split: Split
        get() =
            splits[tall] ?: Split.entries.firstOrNull { it.name == kept.getString(splitKey(), null) } ?: Split.AUTO

    private fun splitKey() = if (tall) SPLIT_TALL else SPLIT_BROAD

    fun choose(split: Split) {
        splits[tall] = split
        kept.edit { putString(splitKey(), split.name) }
    }

    fun share(of: Arrangement): Float = shares[of] ?: kept.getFloat(SHARE + of.name, PanePlan.HALF)

    fun setShare(
        of: Arrangement,
        share: Float,
        done: Boolean,
    ) {
        shares[of] = share
        if (done) kept.edit { putFloat(SHARE + of.name, share) }
    }

    /** The ways back of each pane, while it is shown. */
    internal val backs = mutableMapOf<Area, NavigationEventDispatcher>()

    fun activate(area: Area) {
        if (area !in panes || area == active) return
        active = area
        // At once, and not with the next frame, which can be late while a screen changes: a Back that follows
        // the touch would go to the pane that was left.
        backs.forEach { (of, back) -> back.isEnabled = of == area && !Key.held }
    }

    /** The other pane, while there are two. */
    fun other(than: Area): Area? = if (two) panes.firstOrNull { it != than } else null

    fun useOther() {
        other(active)?.let(::activate)
    }

    fun enlarge(on: Boolean) {
        enlarged = on && two
    }

    fun swap() = keepPanes(panes.reversed())

    private fun keepPanes(now: List<Area>) {
        panes = now
        kept.edit { putString(PANES, now.joinToString(",") { it.name }) }
    }

    /**
     * Opens something in the other pane, which is made when there is none: [folder], and [then] over it. With
     * neither, a new pane begins where [from] is, as on an iPad, and one that is there is only gone to.
     */
    fun openOther(
        from: Area,
        folder: Place.Folder? = null,
        then: Any? = null,
    ) {
        val base = if (from == Area.TASK) active else from
        enlarged = false
        if (two) {
            val to = other(base) ?: return
            active = to
            if (folder != null) show(folder, to)
            if (then != null) pane(to).controller.navigate(then)
            return
        }
        val to = if (base == Area.MAIN) Area.SECOND else Area.MAIN
        openings[to] = Opening(folder ?: folderOf(base), then)
        keepPanes(panes + to)
        active = to
    }

    /** The folder a pane is in, whatever is open over it; `null` where it is in none. */
    fun folderOf(area: Area): Place.Folder? {
        val entry = pane(area).controller.currentBackStackEntry ?: return null
        if (entry.on<FolderRoute>()) return entry.toRoute<FolderRoute>().let { Place.Folder(it.locationId, it.path) }
        return folders[area]?.takeIf { fact(entry)?.place is Place.Folder }
    }

    /** The folder last shown in each pane. */
    private val folders = mutableStateMapOf<Area, Place.Folder>()

    /** Called by the layout once a pane's stack can be moved. */
    internal fun begin(area: Area) {
        val opening = openings.remove(area) ?: return
        val to = pane(area).controller
        to.popBackStack(to.start, inclusive = false)
        opening.folder?.let { show(it, area) }
        opening.then?.let { to.navigate(it) }
    }

    internal fun isBeginning(area: Area) = area in openings

    /** Closes a pane. The one that is left has all the room. */
    fun close(area: Area) {
        if (!two) return
        enlarged = false
        keepPanes(panes - area)
        active = panes.single()
        // What it had open is over: a player stops, and it begins anew the next time.
        pane(area).controller.let { it.popBackStack(it.start, inclusive = false) }
    }

    /** Over two panes it is there for a moment, and what was chosen for a roomier window stays as it is. */
    fun setSidebar(open: Boolean) {
        sidebarCalled = open && plan.cramped
        if (plan.cramped) return
        sidebarOpen = open
        kept.edit { putBoolean(SIDEBAR, open) }
    }

    fun dismissSidebar() {
        sidebarCalled = false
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
                    // A file is opened over something, which is what it goes back to.
                    root = (top && !entry.on<ViewerRoute>()) || entry.on<SyncsRoute>() || entry.on<RecentsRoute>(),
                )
        }
        if (entry.on<FolderRoute>()) {
            folders[area] = entry.toRoute<FolderRoute>().let { Place.Folder(it.locationId, it.path) }
        }
        if (area != Area.TASK) remember(entry, area)
    }

    /** The place on screen, for the next launch: the folder itself, however deep. */
    private fun remember(
        entry: NavBackStackEntry,
        area: Area,
    ) {
        val now =
            if (entry.on<FolderRoute>()) {
                entry.toRoute<FolderRoute>().let { Place.Folder(it.locationId, it.path) }
            } else {
                fact(entry)?.place ?: return
            }
        if (now == Place.Elsewhere) return
        kept.edit { if (now.mayBeKept(places)) putString(placeKey(area), now.text) else remove(placeKey(area)) }
    }

    /** The places there are, which say what may be written down. Until they are known no folder is. */
    private var places = PlacesState()

    /** Called with every change of the places: what was kept and may not be goes, and what is on screen is kept. */
    internal fun know(now: PlacesState) {
        places = now
        for (area in listOf(Area.MAIN, Area.SECOND)) {
            if (last(area)?.mayBeKept(now) == false) kept.edit { remove(placeKey(area)) }
        }
        // The first screen was there before the places were.
        for (area in panes) {
            val entry = pane(area).controller.currentBackStackEntry ?: continue
            if (entry.on<FolderRoute>()) remember(entry, area)
        }
    }

    private fun placeKey(area: Area) = if (area == Area.MAIN) PLACE else PLACE_SECOND

    /** What a pane showed when Ferry was last left. */
    fun last(area: Area): Place? = Place.of(kept.getString(placeKey(area), null))

    /**
     * Shows what a row of the sidebar names, from any kind of screen, at its top, in the pane in use or in
     * [area]. [again] is for the place Ferry was left at: a task that is open stays, and a folder has those it
     * is in above it.
     */
    fun show(
        to: Place,
        area: Area = active,
        again: Boolean = false,
    ) {
        val main = pane(area).controller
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
                leave(main)
                main.navigate(RecentsRoute) { launchSingleTop = true }
            }

            Place.Syncs -> {
                leave(main)
                main.navigate(SyncsRoute) { launchSingleTop = true }
            }

            is Place.Sync -> {
                leave(main)
                // Over the list, which is where Back leads once the window is folded.
                main.navigate(SyncsRoute) { launchSingleTop = true }
                main.navigate(SyncRoute(to.id))
                main.currentBackStackEntry?.let { facts[it.id] = Fact(to, root = true) }
            }

            Place.Elsewhere -> {}
        }
    }

    /** Back to the folder that was shown before Syncs or Recents. */
    fun showBrowse(area: Area = active) {
        val main = pane(area).controller
        closeTasks()
        if (isBrowsing(main)) return
        main.navigate(BrowseRoute) {
            popUpTo(main.start)
            launchSingleTop = true
            restoreState = true
        }
        browseAlone(pane(area))
    }

    /**
     * After Browse was opened: nothing but Browse is there. What was opened without its tab, as at a launch that goes
     * on in Recents, is kept by the library as if it were Browse's, and Browse would lead back to it for ever.
     */
    fun browseAlone(pane: Navigator = place) {
        if (pane.controller.holds(SyncsRoute) || pane.controller.holds(RecentsRoute) ||
            pane.controller.holds(SettingsRoute)
        ) {
            pane.toTop()
        }
    }

    /** Goes away from what is shown. A folder is kept as it was, for [showBrowse]. */
    private fun leave(main: NavHostController) {
        val browsing = isBrowsing(main)
        if (browsing) main.forget()
        main.popBackStack(main.start, inclusive = false, saveState = browsing)
    }

    private fun isBrowsing(main: NavHostController) = fact(main.currentBackStackEntry)?.place is Place.Folder

    /** Settings is a place on a phone and a card beside the sidebar. A page opened from it stays when the phone is unfolded. */
    fun openSettings() {
        if (tasks.currentBackStackEntry?.on<NoTaskRoute>() == true) tasks.navigate(SettingsRoute)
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
                    place.controller
                }
            }

            from.area == Area.TASK || to.leavesFerry() -> {
                tasks
            }

            // Each of two panes is a whole Ferry: a form in one leaves the other free.
            to.isTask() && !two -> {
                tasks
            }

            else -> {
                from.controller
            }
        }

    companion object {
        private const val SIDEBAR = "sidebar"
        private const val SYNCS = "syncs"
        private const val PLACE = "place"
        private const val PLACE_SECOND = "place-second"
        private const val PANES = "panes"
        private const val SPLIT_TALL = "split-tall"
        private const val SPLIT_BROAD = "split-broad"
        private const val SHARE = "share-"

        internal fun panesOf(text: String?): List<Area> =
            text
                .orEmpty()
                .split(',')
                .mapNotNull { name -> Area.entries.firstOrNull { it.name == name && it != Area.TASK } }
                .distinct()
                .ifEmpty { listOf(Area.MAIN) }

        /** Goes through the browser and comes back to the one stack that waits for it. */
        private fun Any.leavesFerry() =
            this is DriveSetupRoute || this is DriveAccountRoute || this is GitHubSignInRoute

        private fun Any.isPlace() =
            this is FolderRoute || this is SyncRoute || this is SyncsRoute || this is RecentsRoute ||
                this is ReviewRoute || this is RunRoute || this is SyncListRoute || this is ConflictRoute ||
                this is AllSyncsRoute || this is SearchRoute ||
                this is RepositoryRoute ||
                this is ViewerRoute

        /** What an iPad shows as a sheet. */
        private fun Any.isTask() =
            this is AddLocationRoute || this is ConnectionFormRoute || this is ConnectionRoute ||
                this is NewSyncRoute || this is NewVaultRoute || this is UnlockVaultRoute || this is TransfersRoute ||
                this is TransferRoute ||
                this is DriveSetupRoute || this is DriveAccountRoute || this is AddRepositoryRoute ||
                this is GitHubSignInRoute || this is GitSettingsRoute || this is QuickSyncRoute ||
                this is SecurityRoute || this is PinRoute || this is VaultSettingsRoute ||
                this is AboutRoute || this is AcknowledgementsRoute || this is LicenceRoute ||
                this is HelpRoute || this is HelpPageRoute ||
                this is PlacesRoute || this is LocationRoute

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
    fun close(screen: NavBackStackEntry): Boolean = controller.currentBackStackEntry?.id == screen.id && popBackStack()

    /** Shows a place at its top: in this pane, or from a task in the pane in use. */
    fun show(to: Place) = if (area == Area.TASK) shell.show(to) else shell.show(to, area)

    fun popBackStack(
        route: Any,
        inclusive: Boolean,
    ): Boolean = controller.popBackStack(route, inclusive)

    /** Back to the top of this stack, or to what a card covers. */
    fun toTop() {
        if (area == Area.TASK) return shell.closeTasks()
        if (controller.popBackStack(controller.start, inclusive = false)) return
        // Its first screen can be missing: a folder opened after Syncs has been seen alone on its stack.
        controller.navigate(BrowseRoute) { popUpTo(controller.graph.id) { inclusive = true } }
    }
}

internal inline fun <reified T : Any> NavBackStackEntry.on(): Boolean = destination.hasRoute(T::class)

/** Whether it is anywhere on the stack. */
private fun NavController.holds(route: Any): Boolean =
    try {
        getBackStackEntry(route)
        true
    } catch (_: IllegalArgumentException) {
        false
    }

private val NavController.start: Int get() = graph.findStartDestination().id

/** Forgets a folder that was kept when it was left. */
private fun NavController.forget() {
    clearBackStack<BrowseRoute>()
}

val LocalShell = staticCompositionLocalOf<Shell> { error("There is no shell here") }

/** The stack this screen is in, for what opens something from inside a screen. */
val LocalNavigator = staticCompositionLocalOf<Navigator> { error("There is no stack of screens here") }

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
    val shell = remember { Shell(context, main, second, tasks, facts) }
    DisposableEffect(shell) {
        val stacks = Area.entries.map(shell::pane)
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
