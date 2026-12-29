package com.roadwaffle.ferry.ui

import androidx.annotation.DrawableRes
import androidx.annotation.Keep
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavController
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavDestination.Companion.hierarchy
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.FerryRuntime
import com.roadwaffle.ferry.runtime.holds
import com.roadwaffle.ferry.ui.browse.BrowseHome
import com.roadwaffle.ferry.ui.browse.FolderScreen
import com.roadwaffle.ferry.ui.browse.RecentsScreen
import com.roadwaffle.ferry.ui.browse.SearchScreen
import com.roadwaffle.ferry.ui.browse.SharedToFerry
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.connections.AddLocationScreen
import com.roadwaffle.ferry.ui.connections.ConnectionFormScreen
import com.roadwaffle.ferry.ui.git.AddRepositoryRoute
import com.roadwaffle.ferry.ui.git.GitSettingsRoute
import com.roadwaffle.ferry.ui.git.RepositoryDialogs
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import com.roadwaffle.ferry.ui.git.openRepository
import com.roadwaffle.ferry.ui.git.repositories
import com.roadwaffle.ferry.ui.settings.AcknowledgementsScreen
import com.roadwaffle.ferry.ui.settings.LicenceScreen
import com.roadwaffle.ferry.ui.settings.SettingsScreen
import com.roadwaffle.ferry.ui.syncs.ConflictsScreen
import com.roadwaffle.ferry.ui.syncs.NewSyncScreen
import com.roadwaffle.ferry.ui.syncs.OptionsScreen
import com.roadwaffle.ferry.ui.syncs.ProblemsScreen
import com.roadwaffle.ferry.ui.syncs.ReviewScreen
import com.roadwaffle.ferry.ui.syncs.SkippedScreen
import com.roadwaffle.ferry.ui.syncs.SyncScreen
import com.roadwaffle.ferry.ui.syncs.SyncStrip
import com.roadwaffle.ferry.ui.syncs.SyncsScreen
import com.roadwaffle.ferry.ui.syncs.TrashScreen
import com.roadwaffle.ferry.ui.transfers.ClashDialog
import com.roadwaffle.ferry.ui.transfers.TransferStrip
import com.roadwaffle.ferry.ui.transfers.TransfersScreen
import com.roadwaffle.ferry.ui.vaults.NewVaultScreen
import com.roadwaffle.ferry.ui.vaults.UnlockVaultScreen
import com.roadwaffle.ferry.ui.viewers.ViewerScreen
import kotlinx.serialization.Serializable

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
)

@Serializable data class NewSyncRoute(
    val locationId: Long? = null,
    val path: String = "",
)

@Serializable data class SyncRoute(
    val id: Long,
)

@Serializable data class ReviewRoute(
    val syncId: Long,
)

@Serializable data object TransfersRoute

@Serializable data object NewVaultRoute

@Serializable data class ViewerRoute(
    val locationId: Long,
    val path: String,
)

/** Asks for a vault's password: one Ferry has, or the one a folder holds. */
@Serializable data class UnlockVaultRoute(
    val locationId: Long,
    val path: String,
)

@Serializable data class SearchRoute(
    val locationId: Long,
    val path: String,
)

/** One of the lists that hang from a sync. */
@Serializable data class SyncListRoute(
    val syncId: Long,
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
                    Main(now.ferry)
                    ClashDialog(now.ferry)
                    RepositoryDialogs(now.ferry)
                    SharedToFerry(now.ferry)
                }
            }
        }
    }

/** A bar at the bottom on a phone, a rail at the side where there is room. */
@Composable
private fun Main(ferry: Ferry) {
    val nav = rememberNavController()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val entry by nav.currentBackStackEntryAsState()
    val current =
        Tab.entries.firstOrNull { tab ->
            entry?.destination?.hierarchy?.any { it.hasRoute(tab.route::class) } ==
                true
        }
    val open: (Tab) -> Unit = { tab ->
        nav.navigate(tab.route) {
            popUpTo(nav.graph.findStartDestination().id) { saveState = true }
            launchSingleTop = true
            restoreState = true
        }
    }
    val destination by Destination.pending.collectAsStateWithLifecycle()
    LaunchedEffect(destination) {
        val to = destination ?: return@LaunchedEffect
        Destination.pending.value = null
        if (to is Destination.Repository) return@LaunchedEffect nav.openRepository(to)
        open(Tab.SYNCS)
        when (to) {
            Destination.Syncs, is Destination.Repository -> {}

            Destination.Transfers -> {
                nav.navigate(TransfersRoute) { launchSingleTop = true }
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
    val icon: @Composable (Tab) -> Unit = { tab ->
        BadgedBox({
            if (tab == Tab.SYNCS && syncs.needingALook > 0) Badge { Text(syncs.needingALook.toString()) }
        }) { Symbol(tab.icon) }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        if (maxWidth >= RAIL_WIDTH) {
            Row(Modifier.fillMaxSize()) {
                NavigationRail {
                    Tab.entries.forEach { tab ->
                        NavigationRailItem(
                            selected = tab == current,
                            onClick = { open(tab) },
                            icon = { icon(tab) },
                            label = { Text(stringResource(tab.title)) },
                        )
                    }
                }
                Column(Modifier.weight(1f)) {
                    Screens(ferry, nav, Modifier.weight(1f))
                    TransferStrip(ferry) { nav.navigate(TransfersRoute) }
                    SyncStrip(ferry) { nav.navigate(SyncRoute(it)) }
                }
            }
        } else {
            Scaffold(
                bottomBar = {
                    // Only where a tab begins: a task on its own screen has the whole height.
                    if (current != null) {
                        Column {
                            TransferStrip(ferry) { nav.navigate(TransfersRoute) }
                            SyncStrip(ferry) { nav.navigate(SyncRoute(it)) }
                            NavigationBar {
                                Tab.entries.forEach { tab ->
                                    NavigationBarItem(
                                        selected = tab == current,
                                        onClick = { open(tab) },
                                        icon = { icon(tab) },
                                        label = { Text(stringResource(tab.title)) },
                                    )
                                }
                            }
                        }
                    }
                },
                contentWindowInsets =
                    androidx.compose.foundation.layout
                        .WindowInsets(0),
            ) { padding ->
                Screens(ferry, nav, Modifier.padding(padding).consumeWindowInsets(padding))
            }
        }
    }
}

private val RAIL_WIDTH = 600.dp

@Composable
private fun Screens(
    ferry: Ferry,
    nav: NavController,
    modifier: Modifier,
) {
    val back: () -> Unit = { nav.popBackStack() }
    NavHost(nav as androidx.navigation.NavHostController, startDestination = BrowseRoute, modifier = modifier) {
        composable<BrowseRoute> {
            BrowseHome(
                ferry,
                onOpen = { location, path -> nav.navigate(FolderRoute(location, path)) },
                onAdd = { nav.navigate(AddLocationRoute) },
                onRepository = { nav.navigate(RepositoryRoute(it)) },
            )
        }
        composable<FolderRoute> { entry ->
            val route = entry.toRoute<FolderRoute>()
            FolderScreen(
                ferry,
                route.locationId,
                route.path,
                onBack = back,
                onOpen = { path -> nav.navigate(FolderRoute(route.locationId, path)) },
                onSync = { path -> nav.navigate(NewSyncRoute(route.locationId, path)) },
                onSearch = { nav.navigate(SearchRoute(route.locationId, route.path)) },
                onView = { nav.navigate(ViewerRoute(route.locationId, it)) },
                onUnlock = { nav.navigate(UnlockVaultRoute(route.locationId, route.path)) },
                onSyncScreen = { nav.navigate(SyncRoute(it)) },
                onRepository = { nav.navigate(RepositoryRoute(it)) },
            )
        }
        composable<RecentsRoute> {
            RecentsScreen(ferry) { location, path -> nav.navigate(FolderRoute(location, path)) }
        }
        composable<SettingsRoute> {
            SettingsScreen(ferry, onGit = { nav.navigate(GitSettingsRoute) }) { nav.navigate(AcknowledgementsRoute) }
        }
        repositories(ferry, nav, back) { location ->
            nav.popBackStack<BrowseRoute>(inclusive = false)
            nav.navigate(FolderRoute(location))
        }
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
                onKind = { kind -> nav.navigate(ConnectionFormRoute(kind.name)) },
                onVault = { nav.navigate(NewVaultRoute) },
                onRepository = { nav.navigate(AddRepositoryRoute) },
            )
        }
        composable<ConnectionFormRoute> { entry ->
            ConnectionFormScreen(
                ferry,
                entry.toRoute<ConnectionFormRoute>().kind,
                onBack = back,
                onAdded = { location ->
                    // Back to where adding began, then into what was added.
                    nav.popBackStack(AddLocationRoute, inclusive = true)
                    nav.navigate(FolderRoute(location))
                },
            )
        }
        composable<SyncsRoute> {
            SyncsScreen(ferry, onNew = { nav.navigate(NewSyncRoute()) }, onOpen = { nav.navigate(SyncRoute(it)) })
        }
        composable<NewSyncRoute> { entry ->
            val route = entry.toRoute<NewSyncRoute>()
            NewSyncScreen(
                ferry,
                route.locationId,
                route.path,
                onBack = back,
                onAdd = { nav.navigate(AddLocationRoute) },
                onStarted = { id ->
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
            )
        }
        composable<ViewerRoute> { entry ->
            val route = entry.toRoute<ViewerRoute>()
            ViewerScreen(ferry, route.locationId, route.path, back)
        }
        composable<NewVaultRoute> {
            NewVaultScreen(ferry, back) { inside ->
                nav.popBackStack<BrowseRoute>(inclusive = false)
                nav.navigate(FolderRoute(inside, ""))
            }
        }
        composable<UnlockVaultRoute> { entry ->
            val route = entry.toRoute<UnlockVaultRoute>()
            val places by ferry.places.state.collectAsStateWithLifecycle()
            val vault =
                places.vaults.firstOrNull { places.holds(it.vault, route.locationId, route.path) }
            UnlockVaultScreen(ferry, vault, route.locationId, route.path, back) { inside ->
                nav.popBackStack()
                nav.navigate(FolderRoute(inside, "")) { launchSingleTop = true }
            }
        }
        composable<TransfersRoute> { TransfersScreen(ferry, back) }
        composable<SearchRoute> { entry ->
            val route = entry.toRoute<SearchRoute>()
            SearchScreen(
                ferry,
                route.locationId,
                route.path,
                back,
                onFolder = { nav.navigate(FolderRoute(route.locationId, it)) },
                onView = { nav.navigate(ViewerRoute(route.locationId, it)) },
            )
        }
        composable<SyncListRoute> { entry ->
            val route = entry.toRoute<SyncListRoute>()
            when (route.list) {
                SyncList.OPTIONS -> {
                    OptionsScreen(ferry, route.syncId, back)
                }

                SyncList.CONFLICTS -> {
                    ConflictsScreen(ferry, route.syncId, back) { location, path ->
                        nav.navigate(FolderRoute(location, path))
                    }
                }

                SyncList.PROBLEMS -> {
                    ProblemsScreen(ferry, route.syncId, back)
                }

                SyncList.TRASH -> {
                    TrashScreen(ferry, route.syncId, back)
                }

                SyncList.SKIPPED -> {
                    SkippedScreen(ferry, route.syncId, back)
                }
            }
        }
        composable<ReviewRoute> { entry -> ReviewScreen(ferry, entry.toRoute<ReviewRoute>().syncId, onBack = back) }
    }
}
