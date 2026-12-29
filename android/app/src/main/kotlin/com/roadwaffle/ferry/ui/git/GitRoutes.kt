package com.roadwaffle.ferry.ui.git

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.navigation.NavGraphBuilder
import androidx.navigation.toRoute
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.RepositoryPage
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.Navigator
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.composable
import kotlinx.serialization.Serializable

@Serializable data class RepositoryRoute(
    val id: Long,
)

/** One of the screens that hang from a repository. */
@Serializable data class RepositoryPageRoute(
    val id: Long,
    val page: RepositoryPage,
)

@Serializable data class CommitRoute(
    val id: Long,
    val commit: String,
)

@Serializable data class DiffRoute(
    val id: Long,
    val of: DiffOf,
    /** The commit, or the number of the pull request. */
    val ref: String,
    val path: String,
)

@Serializable data class PullRequestRoute(
    val id: Long,
    val number: Long,
)

@Serializable data object AddRepositoryRoute

@Serializable data object GitHubSignInRoute

@Serializable data object GitSettingsRoute

/** On top of where the person is: they pressed Sync there, or came from a notification. */
fun Navigator.openRepository(to: Destination.Repository) {
    navigate(RepositoryRoute(to.id)) { launchSingleTop = true }
    if (to.page != RepositoryPage.HOME) navigate(RepositoryPageRoute(to.id, to.page)) { launchSingleTop = true }
}

/** Everything about git: adding a repository, its screens, and GitHub (SPEC §11). */
fun NavGraphBuilder.repositories(
    ferry: Ferry,
    nav: Navigator,
    back: () -> Unit,
) {
    val signIn: () -> Unit = { nav.navigate(GitHubSignInRoute) }
    composable<AddRepositoryRoute> {
        val shell = LocalShell.current
        AddRepositoryScreen(ferry, back, signIn) { shell.show(Place.Folder(it, "")) }
    }
    composable<GitHubSignInRoute> { GitHubSignInScreen(ferry, back) }
    composable<GitSettingsRoute> { GitSettingsScreen(ferry, back, signIn) }
    composable<RepositoryRoute> { entry ->
        val shell = LocalShell.current
        val id = entry.toRoute<RepositoryRoute>().id
        RepositoryScreen(
            ferry,
            id,
            back,
            onPage = { nav.navigate(RepositoryPageRoute(id, it)) },
            onFolder = { shell.show(Place.Folder(it, "")) },
            onGitHub = signIn,
        )
    }
    composable<RepositoryPageRoute> { entry ->
        val route = entry.toRoute<RepositoryPageRoute>()
        RepositoryPageScreen(ferry, nav, route.id, route.page, back, signIn)
    }
    composable<CommitRoute> { entry ->
        val route = entry.toRoute<CommitRoute>()
        CommitScreen(ferry, route.id, route.commit, back) {
            nav.navigate(DiffRoute(route.id, DiffOf.COMMIT, route.commit, it))
        }
    }
    composable<DiffRoute> { entry ->
        val route = entry.toRoute<DiffRoute>()
        DiffScreen(ferry, route.id, route.of, route.ref, route.path, back)
    }
    composable<PullRequestRoute> { entry ->
        val route = entry.toRoute<PullRequestRoute>()
        PullRequestScreen(
            ferry,
            route.id,
            route.number,
            back,
            onFile = { nav.navigate(DiffRoute(route.id, DiffOf.REQUEST, route.number.toString(), it)) },
            onGitHub = signIn,
        )
    }
}

@Composable
private fun RepositoryPageScreen(
    ferry: Ferry,
    nav: Navigator,
    id: Long,
    page: RepositoryPage,
    back: () -> Unit,
    signIn: () -> Unit,
) {
    val opened: (Long) -> Unit = {
        nav.popBackStack()
        nav.navigate(PullRequestRoute(id, it))
    }
    when (page) {
        RepositoryPage.HOME -> {
            LaunchedEffect(id) {
                nav.popBackStack()
                nav.navigate(RepositoryRoute(id))
            }
        }

        RepositoryPage.CHANGES -> {
            ChangesScreen(ferry, id, back) { path, staged ->
                nav.navigate(DiffRoute(id, if (staged) DiffOf.STAGED else DiffOf.UNSTAGED, "", path))
            }
        }

        RepositoryPage.HISTORY -> {
            HistoryScreen(ferry, id, back) { nav.navigate(CommitRoute(id, it)) }
        }

        RepositoryPage.BRANCHES -> {
            BranchesScreen(ferry, id, back)
        }

        RepositoryPage.CONFLICT -> {
            ConflictExitScreen(ferry, id, back) { canOpen ->
                nav.popBackStack()
                if (canOpen) nav.navigate(RepositoryPageRoute(id, RepositoryPage.NEW_REQUEST))
            }
        }

        RepositoryPage.REQUESTS -> {
            PullRequestsScreen(
                ferry,
                id,
                back,
                onOpen = { nav.navigate(PullRequestRoute(id, it)) },
                onNew = { nav.navigate(RepositoryPageRoute(id, RepositoryPage.NEW_REQUEST)) },
                onGitHub = signIn,
            )
        }

        RepositoryPage.NEW_REQUEST -> {
            NewPullRequestScreen(ferry, id, back, opened, signIn)
        }

        RepositoryPage.SETTINGS -> {
            RepositorySettingsScreen(ferry, id, back, onRemoved = {
                nav.controller.popBackStack<RepositoryRoute>(inclusive = true)
            }, onGitHub = signIn)
        }
    }
}
