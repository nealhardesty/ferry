package com.roadwaffle.ferry.ui.settings

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.SectionTitle

private fun counts(vararg counts: Int) = counts.map { "$it" to "$it" }

/** Whether what is opened is listed in Recents, and how much of it. Under it, only with it: what depends on it. */
@Composable
internal fun RecentRows(settings: Settings) {
    SectionTitle(R.string.nav_recents)
    settings.Switch(Keys.RECENTS, R.string.recents_keep, R.drawable.ic_history)
    if (settings.now.isOn(Keys.RECENTS)) {
        settings.Choice(Keys.RECENT_FILES, R.string.recents_files, R.drawable.ic_draft, counts(5, 10, 20, 50, 100))
        settings.Choice(Keys.RECENT_FOLDERS, R.string.recents_folders, R.drawable.ic_folder, counts(5, 10, 20, 50))
        // It only hides them: the page of each document stays remembered.
        settings.Switch(Keys.CONTINUE_READING, R.string.reading_continue, R.drawable.ic_menu_book)
    }
    Note(stringResource(R.string.recents_note))
}
