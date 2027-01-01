package com.roadwaffle.ferry.ui.settings

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.runtime.Notices
import com.roadwaffle.ferry.ui.AcknowledgementsRoute
import com.roadwaffle.ferry.ui.AppearanceRoute
import com.roadwaffle.ferry.ui.AutomationRoute
import com.roadwaffle.ferry.ui.FilesSettingsRoute
import com.roadwaffle.ferry.ui.NotificationsRoute
import com.roadwaffle.ferry.ui.QuickSyncRoute
import com.roadwaffle.ferry.ui.SecurityRoute
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.batteryRequest
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.common.runsWhileAsleep
import com.roadwaffle.ferry.ui.diagnostics.DiagnosticsRoute
import com.roadwaffle.ferry.ui.git.GitSettingsRoute
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpRoute
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.places.PlacesRoute
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import uniffi.ferry_ffi.buildInfo

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    ferry: Ferry,
    /** Opens the screen behind a row, by its route. */
    onPage: (Any) -> Unit,
) {
    val nav = LocalNavigator.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val lock by ferry.lock.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var problem by remember { mutableStateOf<Problem?>(null) }
    val settings = rememberSettings(ferry)
    val theme = settings.now.text(Keys.THEME)
    val name = settings.now.text(Keys.DEVICE_NAME).orEmpty()
    var naming by rememberSaveable { mutableStateOf(false) }
    // The system's own pages change these two; coming back shows what they say.
    var tells by remember { mutableStateOf(Notices.isAllowed(context)) }
    var awake by remember { mutableStateOf(context.runsWhileAsleep()) }
    LifecycleResumeEffect(Unit) {
        tells = Notices.isAllowed(context)
        awake = context.runsWhileAsleep()
        onPauseOrDispose {}
    }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.nav_settings)) },
            navigationIcon = { BarButtons(onBack = null) },
        )
    }) { padding ->
        LazyColumn(Modifier.padding(padding), contentPadding = readable()) {
            item {
                SectionTitle(R.string.settings_locations)
                Row(
                    title = stringResource(R.string.places_row),
                    icon = R.drawable.ic_dns,
                    modifier = Modifier.testTag("settings-places"),
                    detail = placesLine(places.known.size, places.connections.size),
                    onClick = { nav.navigate(PlacesRoute) },
                )
                Row(
                    title = stringResource(R.string.settings_access),
                    icon = R.drawable.ic_smartphone,
                    detail =
                        stringResource(
                            if (places.storageAllowed) R.string.settings_access_on else R.string.settings_access_off,
                        ),
                    onClick = context::openFilesAccess,
                )
                SectionTitle(R.string.settings_syncs)
                Row(
                    title = stringResource(R.string.quick_title),
                    icon = R.drawable.ic_sync,
                    detail = stringResource(R.string.quick_line),
                    onClick = { onPage(QuickSyncRoute) },
                )
                Row(
                    title = stringResource(R.string.git_section),
                    icon = R.drawable.ic_fork_right,
                    detail = stringResource(R.string.git_section_line),
                    onClick = { onPage(GitSettingsRoute) },
                )
                Row(
                    title = stringResource(R.string.automation_title),
                    icon = R.drawable.ic_play_circle,
                    detail = stringResource(R.string.automation_line),
                    onClick = { onPage(AutomationRoute) },
                )
                Row(
                    title = stringResource(R.string.settings_asleep),
                    icon = R.drawable.ic_schedule,
                    detail = stringResource(if (awake) R.string.settings_asleep_on else R.string.settings_asleep_off),
                    onClick = if (awake) null else ({ context.startActivity(context.batteryRequest()) }),
                )
                HelpLink(HelpTopic.BACKGROUND, words = R.string.help_background)
                SectionTitle(R.string.settings_general)
                Row(
                    title = stringResource(R.string.appearance),
                    icon = R.drawable.ic_palette,
                    detail = THEMES.firstOrNull { it.first == theme }?.let { stringResource(it.second) }.orEmpty(),
                    onClick = { onPage(AppearanceRoute) },
                )
                Row(
                    title = stringResource(R.string.security_row),
                    icon = R.drawable.ic_lock,
                    detail = stringResource(if (lock.enabled) R.string.security_on else R.string.security_off),
                    onClick = { onPage(SecurityRoute) },
                )
                Row(
                    title = stringResource(R.string.files_settings),
                    icon = R.drawable.ic_swap_vert,
                    detail = stringResource(R.string.files_settings_line),
                    onClick = { onPage(FilesSettingsRoute) },
                )
                Row(
                    title = stringResource(R.string.settings_notices),
                    icon = R.drawable.ic_notifications,
                    detail = stringResource(if (tells) R.string.tell_on else R.string.tell_off),
                    onClick = { onPage(NotificationsRoute) },
                )
                Row(
                    title = stringResource(R.string.device_name),
                    icon = R.drawable.ic_edit,
                    detail = name,
                    onClick = { naming = true },
                )
                Note(stringResource(R.string.device_name_note))
                SectionTitle(R.string.settings_about)
                Row(
                    title = stringResource(R.string.help),
                    icon = R.drawable.ic_help,
                    detail = stringResource(R.string.help_line),
                    onClick = { onPage(HelpRoute) },
                )
                Row(
                    title = stringResource(R.string.diagnostics),
                    icon = R.drawable.ic_monitoring,
                    detail = stringResource(R.string.diagnostics_line),
                    onClick = { onPage(DiagnosticsRoute) },
                )
                Row(
                    title = stringResource(R.string.settings_version),
                    icon = R.drawable.ic_info,
                    detail = buildInfo().version,
                )
                Row(
                    title = stringResource(R.string.licences_title),
                    icon = R.drawable.ic_description,
                    detail = stringResource(R.string.licences_detail),
                    onClick = { onPage(AcknowledgementsRoute) },
                )
            }
        }
    }
    if (naming) {
        NameDialog(
            title = stringResource(R.string.device_name),
            confirm = stringResource(R.string.save),
            initial = name,
            onDismiss = { naming = false },
            label = R.string.device_name,
        ) { settings.setText(Keys.DEVICE_NAME, it) }
    }
    ProblemDialog(problem, { problem = null })
}

/** "4 locations, 2 connections". */
@Composable
private fun placesLine(
    locations: Int,
    connections: Int,
): String =
    listOf(R.plurals.places_locations to locations, R.plurals.places_count_connections to connections)
        .filter { it.second > 0 }
        .map { (words, count) -> pluralStringResource(words, count, count) }
        .joinToString(", ")
        .ifEmpty { stringResource(R.string.settings_none) }
