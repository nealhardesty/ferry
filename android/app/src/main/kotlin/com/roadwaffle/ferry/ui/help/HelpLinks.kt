package com.roadwaffle.ferry.ui.help

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.navigation.NavGraphBuilder
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.NewSyncRoute
import com.roadwaffle.ferry.ui.NewVaultRoute
import com.roadwaffle.ferry.ui.QuickSyncRoute
import com.roadwaffle.ferry.ui.SecurityRoute
import com.roadwaffle.ferry.ui.SyncsRoute
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.diagnostics.DiagnosticsRoute
import com.roadwaffle.ferry.ui.diagnostics.WakesRoute
import com.roadwaffle.ferry.ui.git.AddRepositoryRoute
import com.roadwaffle.ferry.ui.git.GitSettingsRoute
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.Navigator
import com.roadwaffle.ferry.ui.wide.composable
import kotlinx.serialization.Serializable

@Serializable data object HelpRoute

@Serializable data class HelpPageRoute(
    val id: String,
    /** The heading it opens at; empty for the top. */
    val at: String = "",
    /** What was looked for: the page opens there, with the words highlighted. */
    val find: String = "",
)

/** Where a link in a page leads: `help:<page>`, `help:<page>#<heading>`, or `ferry:<screen>`. */
object HelpLinks {
    private const val PAGE = "help:"
    private const val SCREEN = "ferry:"

    /** The screens a page can open. Only those that are there for everybody, whatever they have set up. */
    internal val screens: Map<String, Any> =
        mapOf(
            "add-location" to AddLocationRoute,
            "background-activity" to WakesRoute,
            "diagnostics" to DiagnosticsRoute,
            "add-repository" to AddRepositoryRoute,
            "git" to GitSettingsRoute,
            "new-sync" to NewSyncRoute(),
            "new-vault" to NewVaultRoute,
            "one-tap" to QuickSyncRoute,
            "security" to SecurityRoute,
            "syncs" to SyncsRoute,
        )

    fun route(to: String): Any? =
        when {
            to.startsWith(PAGE) -> {
                val (page, at) = to.removePrefix(PAGE).split('#', limit = 2) + listOf("")
                HelpTopic.of(page)?.let { HelpPageRoute(it.id, at) }
            }

            to.startsWith(SCREEN) -> {
                screens[to.removePrefix(SCREEN)]
            }

            else -> {
                null
            }
        }
}

/** The quiet way from a screen to its page. It opens over the screen, and Back leads to it again. */
@Composable
fun HelpLink(
    topic: HelpTopic,
    modifier: Modifier = Modifier,
    @StringRes words: Int = R.string.help_learn_more,
    /** The heading to open at. */
    at: String = "",
) {
    val nav = LocalNavigator.current
    TextButton(
        { nav.navigate(HelpPageRoute(topic.id, at)) { launchSingleTop = true } },
        modifier.padding(horizontal = 4.dp).testTag("help-link"),
    ) {
        Symbol(R.drawable.ic_help, Modifier.padding(end = ButtonDefaults.IconSpacing).size(ButtonDefaults.IconSize))
        Text(stringResource(words))
    }
}

/** Help's two screens (SPEC §22.5). */
fun NavGraphBuilder.help(
    nav: Navigator,
    back: () -> Unit,
) {
    composable<HelpRoute> {
        HelpScreen(back) { topic, find -> nav.navigate(HelpPageRoute(topic.id, find = find)) }
    }
    composable<HelpPageRoute> { entry ->
        val route = entry.toRoute<HelpPageRoute>()
        HelpPageScreen(
            route,
            back,
            onLink = { to -> HelpLinks.route(to)?.let { nav.navigate(it) } },
            // The list may be under this page already.
            onAll = {
                if (!nav.controller.popBackStack(HelpRoute, inclusive = false)) nav.navigate(HelpRoute)
            },
        )
    }
}
