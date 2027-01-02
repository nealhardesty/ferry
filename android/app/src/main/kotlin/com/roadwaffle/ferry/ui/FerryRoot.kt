package com.roadwaffle.ferry.ui

import androidx.annotation.DrawableRes
import androidx.annotation.Keep
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavDestination.Companion.hierarchy
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavGraphBuilder
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.FerryRuntime
import com.roadwaffle.ferry.runtime.FoundServer
import com.roadwaffle.ferry.runtime.holds
import com.roadwaffle.ferry.ui.automation.AutomationScreen
import com.roadwaffle.ferry.ui.automation.LinkGone
import com.roadwaffle.ferry.ui.automation.openFavorite
import com.roadwaffle.ferry.ui.automation.openLinked
import com.roadwaffle.ferry.ui.automation.openVault
import com.roadwaffle.ferry.ui.browse.ArchiveScreen
import com.roadwaffle.ferry.ui.browse.BrowseHome
import com.roadwaffle.ferry.ui.browse.FolderScreen
import com.roadwaffle.ferry.ui.browse.RecentsScreen
import com.roadwaffle.ferry.ui.browse.SearchScreen
import com.roadwaffle.ferry.ui.browse.SharedToFerry
import com.roadwaffle.ferry.ui.browse.isZip
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.connections.AddLocationScreen
import com.roadwaffle.ferry.ui.connections.ConnectionEditScreen
import com.roadwaffle.ferry.ui.connections.ConnectionFormScreen
import com.roadwaffle.ferry.ui.connections.ConnectionScreen
import com.roadwaffle.ferry.ui.diagnostics.diagnostics
import com.roadwaffle.ferry.ui.drive.DriveAccountScreen
import com.roadwaffle.ferry.ui.drive.DriveArrivals
import com.roadwaffle.ferry.ui.drive.driveScreens
import com.roadwaffle.ferry.ui.editor.EditorScreen
import com.roadwaffle.ferry.ui.editor.KeptText
import com.roadwaffle.ferry.ui.git.AddRepositoryRoute
import com.roadwaffle.ferry.ui.git.RepositoryDialogs
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import com.roadwaffle.ferry.ui.git.openRepository
import com.roadwaffle.ferry.ui.git.repositories
import com.roadwaffle.ferry.ui.help.help
import com.roadwaffle.ferry.ui.lock.Guarded
import com.roadwaffle.ferry.ui.lock.PinPurpose
import com.roadwaffle.ferry.ui.lock.PinScreen
import com.roadwaffle.ferry.ui.places.LocationRoute
import com.roadwaffle.ferry.ui.places.LocationScreen
import com.roadwaffle.ferry.ui.places.PlacesRoute
import com.roadwaffle.ferry.ui.places.PlacesScreen
import com.roadwaffle.ferry.ui.settings.AboutRoute
import com.roadwaffle.ferry.ui.settings.AboutScreen
import com.roadwaffle.ferry.ui.settings.AcknowledgementsScreen
import com.roadwaffle.ferry.ui.settings.AppearanceScreen
import com.roadwaffle.ferry.ui.settings.FilesScreen
import com.roadwaffle.ferry.ui.settings.LicenceScreen
import com.roadwaffle.ferry.ui.settings.NotificationsScreen
import com.roadwaffle.ferry.ui.settings.SecurityScreen
import com.roadwaffle.ferry.ui.settings.SettingsScreen
import com.roadwaffle.ferry.ui.syncs.ConflictScreen
import com.roadwaffle.ferry.ui.syncs.ConflictsScreen
import com.roadwaffle.ferry.ui.syncs.NewSyncScreen
import com.roadwaffle.ferry.ui.syncs.OptionsScreen
import com.roadwaffle.ferry.ui.syncs.ProblemsScreen
import com.roadwaffle.ferry.ui.syncs.QuickSyncBanner
import com.roadwaffle.ferry.ui.syncs.QuickSyncSettings
import com.roadwaffle.ferry.ui.syncs.ReviewScreen
import com.roadwaffle.ferry.ui.syncs.RunScreen
import com.roadwaffle.ferry.ui.syncs.SkipBanner
import com.roadwaffle.ferry.ui.syncs.SkipQuestions
import com.roadwaffle.ferry.ui.syncs.SkippedScreen
import com.roadwaffle.ferry.ui.syncs.SyncScreen
import com.roadwaffle.ferry.ui.syncs.SyncsScreen
import com.roadwaffle.ferry.ui.syncs.TrashScreen
import com.roadwaffle.ferry.ui.syncs.vaultOpener
import com.roadwaffle.ferry.ui.transfers.TransferQuestions
import com.roadwaffle.ferry.ui.transfers.TransferScreen
import com.roadwaffle.ferry.ui.transfers.TransferStrip
import com.roadwaffle.ferry.ui.transfers.TransfersScreen
import com.roadwaffle.ferry.ui.vaults.AddVaultScreen
import com.roadwaffle.ferry.ui.vaults.NewVaultScreen
import com.roadwaffle.ferry.ui.vaults.UnlockVaultScreen
import com.roadwaffle.ferry.ui.vaults.VaultSettingsScreen
import com.roadwaffle.ferry.ui.viewers.Viewer
import com.roadwaffle.ferry.ui.viewers.ViewerScreen
import com.roadwaffle.ferry.ui.welcome.WelcomeScreen
import com.roadwaffle.ferry.ui.welcome.isWelcome
import com.roadwaffle.ferry.ui.wide.Key
import com.roadwaffle.ferry.ui.wide.Layout
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.Navigator
import com.roadwaffle.ferry.ui.wide.NothingChosen
import com.roadwaffle.ferry.ui.wide.OnKey
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.Shell
import com.roadwaffle.ferry.ui.wide.StatusStrip
import com.roadwaffle.ferry.ui.wide.StripStyle
import com.roadwaffle.ferry.ui.wide.composable
import com.roadwaffle.ferry.ui.wide.rememberShell
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ItemPlace

@Serializable data object BrowseRoute

@Serializable data object SyncsRoute

@Serializable data object RecentsRoute

@Serializable data object SettingsRoute

@Serializable data object AcknowledgementsRoute

@Serializable data class LicenceRoute(
    val list: String,
    val title: String,
)

@Serializable data class FolderRoute(
    val locationId: Long,
    val path: String = "",
)

@Serializable data object AddLocationRoute

@Serializable data class ConnectionFormRoute(
    val kind: String,
    /** The connection that is changed, instead of adding one. */
    val editing: Long? = null,
    val oneShare: Boolean = false,
    /** A server found on the network, which the form begins with. */
    val foundName: String? = null,
    val foundAddress: String = "",
    val foundPort: Int = 0,
)

@Serializable data class ConnectionRoute(
    val id: Long,
)

/** Set Up Google Drive, and the account behind a Drive that is there. */
@Serializable data object DriveSetupRoute

@Serializable data class DriveAccountRoute(
    val connectionId: Long,
)

@Serializable data class NewSyncRoute(
    val locationId: Long? = null,
    val path: String = "",
    /** The other folder follows this one, and nothing goes back. */
    val mirror: Boolean = false,
)

@Serializable data class SyncRoute(
    val id: Long,
    /** Opens at what it did. */
    val history: Boolean = false,
)

/** One run of a sync, file by file. */
@Serializable data class RunRoute(
    val syncId: Long,
    val runId: Long,
)

@Serializable data object QuickSyncRoute

/** Who may open Ferry, and when vaults lock. */
@Serializable data object SecurityRoute

/** The screens behind the rows of Settings. */
@Serializable data object AppearanceRoute

@Serializable data object FilesSettingsRoute

@Serializable data object NotificationsRoute

/** What other apps may start. */
@Serializable data object AutomationRoute

@Serializable data class PinRoute(
    val purpose: PinPurpose,
)

@Serializable data class VaultSettingsRoute(
    val id: Long,
)

@Serializable data class ReviewRoute(
    val syncId: Long,
)

@Serializable data object TransfersRoute

@Serializable data class TransferRoute(
    val id: Long,
)

@Serializable data object NewVaultRoute

@Serializable data object AddVaultRoute

@Serializable data class ViewerRoute(
    val locationId: Long,
    val path: String,
    /** A text, straight into editing. */
    val editing: Boolean = false,
)

/** A zip, opened as a folder that can only be read. */
@Serializable data class ArchiveRoute(
    val locationId: Long,
    val path: String,
    val inner: String = "",
)

/** One file in a zip. */
@Serializable data class ArchiveFileRoute(
    val locationId: Long,
    val path: String,
    val entry: String,
)

/** Where a file that Ferry shows itself is shown. */
internal fun viewing(
    location: Long,
    path: String,
): Any = if (isZip(path)) ArchiveRoute(location, path) else ViewerRoute(location, path)

/** Asks for a vault's password: one Ferry has, or the one a folder holds. */
@Serializable data class UnlockVaultRoute(
    val locationId: Long,
    val path: String,
    /** A folder of it that is synced as soon as it is open. */
    val thenSync: String? = null,
    /** Another app asked for this screen: a finger is then asked for only once the person wants it. */
    val byApp: Boolean = false,
    /** A sync that waited for it, which runs as soon as it is open. */
    val runs: Long? = null,
    /** Only opened, and then back to where it was asked for. */
    val stays: Boolean = false,
)

@Serializable data class SearchRoute(
    val locationId: Long,
    val path: String,
    val showHidden: Boolean = false,
)

/** One of the lists that hang from a sync. */
@Serializable data class SyncListRoute(
    val syncId: Long,
    val list: SyncList,
)

/** One conflict, looked at closely. */
@Serializable data class ConflictRoute(
    val id: Long,
)

/** The conflicts, or the problems, of every sync. */
@Serializable data class AllSyncsRoute(
    val list: SyncList,
)

@Keep @Serializable
enum class SyncList { OPTIONS, CONFLICTS, PROBLEMS, TRASH, SKIPPED }

private enum class Tab(
    val route: Any,
    @param:StringRes val title: Int,
    @param:DrawableRes val icon: Int,
) {
    BROWSE(BrowseRoute, R.string.nav_browse, R.drawable.ic_folder),
    SYNCS(SyncsRoute, R.string.nav_syncs, R.drawable.ic_sync),
    RECENTS(RecentsRoute, R.string.nav_recents, R.drawable.ic_history),
    SETTINGS(SettingsRoute, R.string.nav_settings, R.drawable.ic_settings),
}

@Composable
fun FerryRoot(runtime: FerryRuntime) =
    FerryTheme {
        val state by runtime.state.collectAsStateWithLifecycle()
        Surface(Modifier.fillMaxSize()) {
            when (val now = state) {
                CoreState.Starting -> {
                    Waiting(words = R.string.starting)
                }

                is CoreState.Failed -> {
                    EmptyState(
                        icon = R.drawable.ic_error,
                        title = stringResource(R.string.start_failed),
                        detail = "${stringResource(
                            now.problem.advice,
                        )}\n${stringResource(R.string.details, now.problem.code)}",
                        modifier = Modifier.safeDrawingPadding(),
                        action = stringResource(R.string.try_again),
                        onAction = runtime::start,
                    )
                }

                is CoreState.Ready -> {
                    Guarded(now.ferry) { Touches(now.ferry) { Opened(now.ferry) } }
                }
            }
        }
    }

/** Ferry with its core running and nothing locked. */
@Composable
private fun Opened(ferry: Ferry) {
    // What Welcome ended with is opened once there is something to open it in.
    var next by remember { mutableStateOf<Any?>(null) }
    if (isWelcome(ferry)) return WelcomeScreen(ferry) { next = it }
    val shell = rememberShell()
    Box {
        Main(ferry, shell)
        QuickSyncBanner(
            ferry,
            Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 88.dp),
        ) { id ->
            shell.place.navigate(SyncRoute(id)) { launchSingleTop = true }
            shell.place.navigate(SyncListRoute(id, SyncList.OPTIONS))
        }
        SkipBanner(ferry, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 88.dp))
    }
    SkipQuestions(ferry)
    LaunchedEffect(Unit) {
        next?.let { shell.place.navigate(it) }
        next = null
    }
    TransferQuestions(ferry)
    CompositionLocalProvider(LocalShell provides shell) {
        RepositoryDialogs(ferry)
        SharedToFerry(ferry)
        KeptText(ferry, shell)
    }
}

private fun NavBackStackEntry?.isFolder() = this?.destination?.hasRoute(FolderRoute::class) == true

/** A bar at the bottom on a phone, one sidebar with everything where there is room (SPEC §16.1). */
@Composable
private fun Main(
    ferry: Ferry,
    shell: Shell,
) {
    // The one bar works on the pane in use.
    val nav = shell.place.controller
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val entry by nav.currentBackStackEntryAsState()
    val current =
        Tab.entries.firstOrNull { tab ->
            entry?.destination?.hierarchy?.any { it.hasRoute(tab.route::class) } ==
                true
        }
    val open: (Tab) -> Unit = { tab ->
        val nav = shell.place.controller
        nav.navigate(tab.route) {
            popUpTo(nav.graph.findStartDestination().id) { saveState = true }
            launchSingleTop = true
            restoreState = true
        }
        if (tab == Tab.BROWSE) shell.browseAlone()
    }
    val scope = rememberCoroutineScope()
    var gone by remember { mutableStateOf<Destination?>(null) }
    gone?.let { LinkGone(byLink = it is Destination.Folder) { gone = null } }
    if (!shell.plan.wide) {
        OnKey(Key.BROWSE) { open(Tab.BROWSE) }
        OnKey(Key.SYNCS) { open(Tab.SYNCS) }
        OnKey(Key.RECENTS) { open(Tab.RECENTS) }
    }
    val destination by Destination.pending.collectAsStateWithLifecycle()
    LaunchedEffect(destination) {
        val to = destination ?: return@LaunchedEffect
        Destination.pending.value = null
        shell.closeTasks()
        if (to is Destination.Repository) return@LaunchedEffect shell.place.openRepository(to)
        if (to is Destination.Recents) return@LaunchedEffect open(Tab.RECENTS)
        if (to is Destination.Folder) {
            // It may have to look first, and this effect ends as soon as the destination is taken.
            scope.launch { if (!shell.openLinked(ferry, to)) gone = to }
            return@LaunchedEffect
        }
        if (to is Destination.Favorite || to is Destination.Vault) {
            scope.launch {
                val there =
                    if (to is Destination.Vault) {
                        shell.openVault(ferry, to)
                    } else {
                        shell.openFavorite(ferry, to as Destination.Favorite)
                    }
                if (!there) gone = to
            }
            return@LaunchedEffect
        }
        open(Tab.SYNCS)
        val nav = shell.place.controller
        when (to) {
            Destination.Syncs, Destination.Recents, is Destination.Repository, is Destination.Folder,
            is Destination.Favorite, is Destination.Vault,
            -> {}

            is Destination.AskToRun -> {
                Destination.asksToRun.value = to.id
                nav.navigate(SyncRoute(to.id)) { launchSingleTop = true }
            }

            Destination.Transfers -> {
                shell.task.navigate(TransfersRoute) { launchSingleTop = true }
            }

            is Destination.Connection -> {
                shell.task.navigate(ConnectionRoute(to.id)) { launchSingleTop = true }
            }

            is Destination.Sync -> {
                nav.navigate(SyncRoute(to.id)) { launchSingleTop = true }
            }

            is Destination.Conflicts -> {
                nav.navigate(SyncRoute(to.id)) { launchSingleTop = true }
                nav.navigate(SyncListRoute(to.id, SyncList.CONFLICTS))
            }

            is Destination.Review -> {
                nav.navigate(SyncRoute(to.id)) { launchSingleTop = true }
                nav.navigate(ReviewRoute(to.id))
            }
        }
    }
    DriveArrivals(ferry, shell.task.controller) {
        shell.task.navigate(DriveSetupRoute) { launchSingleTop = true }
    }
    val icon: @Composable (Tab) -> Unit = { tab ->
        BadgedBox({
            if (tab == Tab.SYNCS && syncs.needingALook > 0) Badge { Text(syncs.needingALook.toString()) }
        }) { Symbol(tab.icon) }
    }
    // Only where a tab begins: a task on its own screen has the whole height.
    // With two panes it stays, so that nothing moves when the other is used.
    val shown = current ?: if (shell.two) shell.tabOf(entry) else null
    val tabs: (@Composable () -> Unit)? =
        if (shown == null) {
            null
        } else {
            {
                Column {
                    TransferStrip(ferry) { shell.task.navigate(TransfersRoute) }
                    StatusStrip(ferry, StripStyle.FOOT)
                    if (shell.two) {
                        SmallBar(shown, icon) { tab ->
                            // The one it is in: back to where it begins.
                            if (tab == shown) shell.place.toTop() else open(tab)
                        }
                        return@Column
                    }
                    NavigationBar {
                        Tab.entries.forEach { tab ->
                            NavigationBarItem(
                                selected = tab == current,
                                onClick = { open(tab) },
                                icon = { icon(tab) },
                                label = { TabName(tab) },
                            )
                        }
                    }
                }
            }
        }
    // Deep in a folder there is no bar. What could not be copied and what is syncing are said there all the same.
    val strips: (@Composable () -> Unit)? =
        if (shown == null && entry.isFolder()) ({ FolderStrips(ferry, shell) }) else null
    Layout(ferry, shell, tabs, strips) { navigator -> screens(ferry, navigator) }
}

/** At the foot of a folder on a phone. Each takes room only while it has something to say. */
@Composable
private fun FolderStrips(
    ferry: Ferry,
    shell: Shell,
) {
    TransferStrip(ferry) { shell.task.navigate(TransfersRoute) }
    StatusStrip(ferry, StripStyle.FOLDER)
}

/** Which tab a screen that is deeper belongs to. */
private fun Shell.tabOf(entry: NavBackStackEntry?): Tab =
    when (fact(entry)?.place) {
        Place.Syncs, is Place.Sync -> Tab.SYNCS
        Place.Recents -> Tab.RECENTS
        else -> Tab.BROWSE
    }

/** On one line: with the largest letters a word would be broken in the middle, so there it is only as large as fits. */
@Composable
private fun TabName(tab: Tab) =
    Text(
        stringResource(tab.title),
        autoSize = TextAutoSize.StepBased(minFontSize = 8.sp, maxFontSize = LocalTextStyle.current.fontSize),
        maxLines = 1,
        softWrap = false,
    )

/** The bar at the foot with two panes above it: symbols alone, since both want the height. */
@Composable
private fun SmallBar(
    shown: Tab,
    icon: @Composable (Tab) -> Unit,
    onOpen: (Tab) -> Unit,
) = Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
    Row(
        Modifier
            .navigationBarsPadding()
            .fillMaxWidth()
            .height(48.dp)
            .selectableGroup(),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Tab.entries.forEach { tab ->
            val words = stringResource(tab.title)
            val chosen = tab == shown
            Box(
                Modifier
                    .size(64.dp, 48.dp)
                    .selectable(chosen, role = Role.Tab) { onOpen(tab) }
                    .semantics { contentDescription = words },
                Alignment.Center,
            ) {
                Surface(
                    shape = CircleShape,
                    color = if (chosen) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
                ) { Box(Modifier.size(56.dp, 32.dp), Alignment.Center) { icon(tab) } }
            }
        }
    }
}

/** Every screen, in whichever stack it is opened: [nav] says where what it opens goes. */
private fun NavGraphBuilder.screens(
    ferry: Ferry,
    nav: Navigator,
) {
    val back: () -> Unit = { nav.popBackStack() }
    composable<BrowseRoute> {
        if (LocalShell.current.plan.wide) return@composable NothingChosen()
        BrowseHome(
            ferry,
            onOpen = { location, path -> nav.navigate(FolderRoute(location, path)) },
            onView = { location, path -> nav.navigate(viewing(location, path)) },
            onAdd = { nav.navigate(AddLocationRoute) },
        )
    }
    composable<FolderRoute> { entry ->
        val route = entry.toRoute<FolderRoute>()
        FolderScreen(
            ferry,
            route.locationId,
            route.path,
            onBack = back,
            onOpen = { location, path -> nav.navigate(FolderRoute(location, path)) },
            onSync = { path -> nav.navigate(NewSyncRoute(route.locationId, path)) },
            onMirror = { path -> nav.navigate(NewSyncRoute(route.locationId, path, mirror = true)) },
            onSearch = { hidden -> nav.navigate(SearchRoute(route.locationId, route.path, hidden)) },
            onView = { location, path -> nav.navigate(viewing(location, path)) },
            onUnlock = { then -> nav.navigate(UnlockVaultRoute(route.locationId, route.path, then)) },
            onSyncScreen = { nav.navigate(SyncRoute(it)) },
            onDriveAccount = { nav.navigate(DriveAccountRoute(it)) },
            onRepository = { nav.navigate(RepositoryRoute(it)) },
            onGone = nav::toTop,
        )
    }
    composable<RecentsRoute> {
        RecentsScreen(
            ferry,
            onOpen = { location, path -> nav.navigate(FolderRoute(location, path)) },
            onView = { location, path -> nav.navigate(viewing(location, path)) },
        )
    }
    composable<SettingsRoute> {
        SettingsScreen(ferry) { nav.navigate(it) }
    }
    composable<AppearanceRoute> { AppearanceScreen(ferry, back) }
    composable<FilesSettingsRoute> { FilesScreen(ferry, back) }
    composable<NotificationsRoute> { NotificationsScreen(ferry, back) }
    diagnostics(ferry, nav, back)
    repositories(ferry, nav, back)
    help(nav, back)
    composable<AutomationRoute> { AutomationScreen(ferry, back) }
    composable<AboutRoute> { AboutScreen(back) { nav.navigate(AcknowledgementsRoute) } }
    composable<AcknowledgementsRoute> {
        AcknowledgementsScreen(back) { list, title -> nav.navigate(LicenceRoute(list, title)) }
    }
    composable<LicenceRoute> { entry ->
        val route = entry.toRoute<LicenceRoute>()
        LicenceScreen(route.list, route.title, back)
    }
    composable<AddLocationRoute> {
        AddLocationScreen(
            ferry,
            onBack = back,
            onKind = {
                nav.navigate(if (it == ConnectionKind.GOOGLE_DRIVE) DriveSetupRoute else ConnectionFormRoute(it.name))
            },
            onVault = { nav.navigate(NewVaultRoute) },
            onExistingVault = { nav.navigate(AddVaultRoute) },
            onRepository = { nav.navigate(AddRepositoryRoute) },
            onFound = {
                nav.navigate(
                    ConnectionFormRoute(
                        ConnectionKind.SMB.name,
                        foundName = it.name,
                        foundAddress = it.address,
                        foundPort = it.port,
                    ),
                )
            },
        )
    }
    composable<PlacesRoute> { PlacesScreen(ferry, back) }
    composable<LocationRoute> { entry ->
        LocationScreen(ferry, entry.toRoute<LocationRoute>().id) { nav.close(entry) }
    }
    composable<ConnectionRoute> { entry ->
        val id = entry.toRoute<ConnectionRoute>().id
        val places by ferry.places.state.collectAsStateWithLifecycle()
        // A Drive signs in with its account, in a browser. What it was is remembered: it can be removed here.
        val drive = remember(places.loaded) { places.connections[id]?.kind == ConnectionKind.GOOGLE_DRIVE }
        if (drive) return@composable DriveAccountScreen(ferry, id, back)
        ConnectionScreen(
            ferry,
            id,
            onBack = back,
            onEdit = { one, oneShare -> nav.navigate(ConnectionFormRoute(one.kind.name, one.id, oneShare)) },
            onOpen = { nav.navigate(FolderRoute(it)) },
        )
    }
    composable<ConnectionFormRoute> { entry ->
        val route = entry.toRoute<ConnectionFormRoute>()
        if (route.editing != null) {
            return@composable ConnectionEditScreen(ferry, route.editing, route.oneShare, back)
        }
        ConnectionFormScreen(
            ferry,
            route.kind,
            onBack = back,
            found = route.foundName?.let { FoundServer(it, route.foundAddress, route.foundPort) },
            onAdded = { location ->
                // Back to where adding began, then into what was added.
                nav.popBackStack(AddLocationRoute, inclusive = true)
                nav.navigate(FolderRoute(location))
            },
        )
    }
    driveScreens(ferry, nav)
    composable<SyncsRoute> {
        SyncsScreen(
            ferry,
            onNew = { nav.navigate(NewSyncRoute()) },
            onOpen = { nav.navigate(SyncRoute(it)) },
            onReview = { nav.navigate(ReviewRoute(it)) },
            onHistory = { nav.navigate(SyncRoute(it, history = true)) },
            onList = { id, list -> nav.navigate(SyncListRoute(id, list)) },
            onAll = { nav.navigate(AllSyncsRoute(it)) },
        )
    }
    composable<AllSyncsRoute> { entry -> SyncListScreen(ferry, nav, null, entry.toRoute<AllSyncsRoute>().list, back) }
    composable<ConflictRoute> { entry ->
        ConflictScreen(
            ferry,
            entry.toRoute<ConflictRoute>().id,
            back,
            onView = { location, path -> nav.navigate(viewing(location, path)) },
            onFolder = { location, path -> nav.navigate(FolderRoute(location, path)) },
        )
    }
    composable<NewSyncRoute> { entry ->
        val route = entry.toRoute<NewSyncRoute>()
        NewSyncScreen(
            ferry,
            route.locationId,
            route.path,
            route.mirror,
            onBack = back,
            onAdd = { nav.navigate(AddLocationRoute) },
            onStarted = { id ->
                ferry.quick.made(id)
                nav.popBackStack()
                nav.navigate(SyncRoute(id))
            },
        )
    }
    composable<SyncRoute> { entry ->
        SyncScreen(
            ferry,
            entry.toRoute<SyncRoute>().id,
            onBack = back,
            onReview = { nav.navigate(ReviewRoute(it)) },
            onList = { id, list -> nav.navigate(SyncListRoute(id, list)) },
            onFolder = { location, path -> nav.navigate(FolderRoute(location, path)) },
            onRun = { run -> nav.navigate(RunRoute(entry.toRoute<SyncRoute>().id, run)) },
            atHistory = entry.toRoute<SyncRoute>().history,
        )
    }
    composable<RunRoute> { entry ->
        val route = entry.toRoute<RunRoute>()
        RunScreen(
            ferry,
            route.syncId,
            route.runId,
            back,
            onReview = { nav.navigate(ReviewRoute(route.syncId)) },
            onConflicts = { nav.navigate(SyncListRoute(route.syncId, SyncList.CONFLICTS)) },
        )
    }
    composable<QuickSyncRoute> { QuickSyncSettings(ferry, back) }
    composable<SecurityRoute> {
        SecurityScreen(
            ferry,
            back,
            onPin = { nav.navigate(PinRoute(it)) },
            onVault = { nav.navigate(VaultSettingsRoute(it)) },
        )
    }
    composable<PinRoute> { PinScreen(ferry, it.toRoute<PinRoute>().purpose, back) }
    composable<VaultSettingsRoute> { VaultSettingsScreen(ferry, it.toRoute<VaultSettingsRoute>().id, back) }
    composable<ViewerRoute> { entry ->
        val route = entry.toRoute<ViewerRoute>()
        if (Viewer.of(route.path)?.isText == true) {
            return@composable EditorScreen(ferry, route.locationId, route.path, route.editing, back)
        }
        ViewerScreen(ferry, route.locationId, route.path, back)
    }
    composable<ArchiveRoute> { entry ->
        val route = entry.toRoute<ArchiveRoute>()
        ArchiveScreen(
            ferry,
            ItemPlace(route.locationId, route.path),
            route.inner,
            onBack = back,
            onFolder = { nav.navigate(route.copy(inner = it)) },
            onView = { nav.navigate(ArchiveFileRoute(route.locationId, route.path, it)) },
            onTransfers = { nav.navigate(TransfersRoute) },
        )
    }
    composable<ArchiveFileRoute> { entry ->
        val route = entry.toRoute<ArchiveFileRoute>()
        val zip = ItemPlace(route.locationId, route.path)
        if (Viewer.of(route.entry)?.isText == true) {
            return@composable EditorScreen(ferry, route.locationId, route.entry, editing = false, back, zip)
        }
        ViewerScreen(ferry, route.locationId, route.entry, back, zip)
    }
    composable<NewVaultRoute> {
        NewVaultScreen(ferry, back) { inside ->
            nav.toTop()
            nav.navigate(FolderRoute(inside, ""))
        }
    }
    composable<AddVaultRoute> {
        AddVaultScreen(ferry, back) { inside ->
            nav.toTop()
            nav.navigate(FolderRoute(inside, ""))
        }
    }
    composable<UnlockVaultRoute> { entry ->
        val route = entry.toRoute<UnlockVaultRoute>()
        val places by ferry.places.state.collectAsStateWithLifecycle()
        val vault =
            places.vaults.firstOrNull { places.holds(it.vault, route.locationId, route.path) }
        val open = vaultOpener()
        UnlockVaultScreen(
            ferry,
            vault,
            route.locationId,
            route.path,
            back,
            asksFinger = !route.byApp,
            runs = route.runs,
        ) { inside ->
            nav.popBackStack()
            route.runs?.let { id -> ferry.quick.goOn(id) { open(it, id) } }
            if (route.stays) return@UnlockVaultScreen
            val then = route.thenSync
            if (then == null) {
                nav.navigate(FolderRoute(inside, "")) { launchSingleTop = true }
            } else {
                ferry.quick.carryOn(inside, then) { nav.navigate(NewSyncRoute(inside, then)) }
            }
        }
    }
    composable<TransfersRoute> { TransfersScreen(ferry, back) { nav.navigate(TransferRoute(it)) } }
    composable<TransferRoute> { entry ->
        TransferScreen(ferry, entry.toRoute<TransferRoute>().id) { nav.close(entry) }
    }
    composable<SearchRoute> { entry ->
        val route = entry.toRoute<SearchRoute>()
        SearchScreen(
            ferry,
            route.locationId,
            route.path,
            route.showHidden,
            back,
            onFolder = { nav.navigate(FolderRoute(route.locationId, it)) },
            onView = { location, path -> nav.navigate(viewing(location, path)) },
        )
    }
    composable<SyncListRoute> { entry ->
        val route = entry.toRoute<SyncListRoute>()
        SyncListScreen(ferry, nav, route.syncId, route.list, back)
    }
    composable<ReviewRoute> { entry ->
        val id = entry.toRoute<ReviewRoute>().syncId
        ReviewScreen(ferry, id, onBack = back) { run -> nav.navigate(RunRoute(id, run)) }
    }
}

/** A list that hangs from a sync, or, where there is no one sync, the conflicts or the problems of all. */
@Composable
private fun SyncListScreen(
    ferry: Ferry,
    nav: Navigator,
    syncId: Long?,
    list: SyncList,
    back: () -> Unit,
) {
    val folder = { location: Long, path: String -> nav.navigate(FolderRoute(location, path)) }
    when {
        list == SyncList.PROBLEMS -> {
            ProblemsScreen(ferry, syncId, back, folder)
        }

        list == SyncList.CONFLICTS || syncId == null -> {
            ConflictsScreen(
                ferry,
                syncId,
                back,
                onView = { location, path -> nav.navigate(viewing(location, path)) },
                onFolder = folder,
                onLook = { nav.navigate(ConflictRoute(it)) },
            )
        }

        list == SyncList.OPTIONS -> {
            OptionsScreen(ferry, syncId, back)
        }

        list == SyncList.TRASH -> {
            TrashScreen(ferry, syncId, back)
        }

        list == SyncList.SKIPPED -> {
            SkippedScreen(ferry, syncId, back)
        }
    }
}
