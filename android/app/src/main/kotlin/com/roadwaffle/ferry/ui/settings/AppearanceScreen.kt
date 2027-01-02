package com.roadwaffle.ferry.ui.settings

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SectionTitle

/** The words of each theme, by what the core calls it. */
internal val THEMES =
    listOf("system" to R.string.theme_system, "light" to R.string.theme_light, "dark" to R.string.theme_dark)

private val VIEWS =
    listOf("list" to R.string.view_list, "icons" to R.string.view_icons, "tree" to R.string.view_tree)
private val SIZES =
    listOf("small" to R.string.icons_small, "medium" to R.string.icons_medium, "large" to R.string.icons_large)

@Composable
private fun List<Pair<String, Int>>.answers() = map { (name, words) -> "\"$name\"" to stringResource(words) }

/** Light or dark, and what a folder starts with (SPEC §18). The colors are the phone's own. */
@Composable
fun AppearanceScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val settings = rememberSettings(ferry)
    SettingsPage(R.string.appearance, "appearance", onBack) {
        settings.Choice(Keys.THEME, R.string.theme, R.drawable.ic_palette, THEMES.answers())
        settings.Switch(Keys.DECORATION, R.string.decorative, R.drawable.ic_play_circle)
        Note(stringResource(R.string.decorative_body))
        SectionTitle(R.string.appearance_folders)
        settings.Choice(Keys.DEFAULT_VIEW, R.string.default_view, R.drawable.ic_list, VIEWS.answers())
        settings.Choice(Keys.ICON_SIZE, R.string.default_icon_size, R.drawable.ic_image, SIZES.answers())
        settings.Switch(Keys.FOLDERS_FIRST, R.string.default_folders_first, R.drawable.ic_folder)
        settings.Switch(Keys.SHOW_HIDDEN, R.string.default_hidden, R.drawable.ic_visibility)
        Note(stringResource(R.string.appearance_note))
    }
}
