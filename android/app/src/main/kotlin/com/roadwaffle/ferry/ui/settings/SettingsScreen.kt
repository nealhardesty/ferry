package com.roadwaffle.ferry.ui.settings

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Notices
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.browse.words
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.batteryRequest
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.common.openNotificationSettings
import com.roadwaffle.ferry.ui.common.runsWhileAsleep
import com.roadwaffle.ferry.ui.connections.stateWords
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.buildInfo

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    ferry: Ferry,
    onGit: () -> Unit,
    onOneTap: () -> Unit,
    onSecurity: () -> Unit,
    onHelp: () -> Unit,
    onAcknowledgements: () -> Unit,
) {
    val nav = LocalNavigator.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val lock by ferry.lock.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var removing by remember { mutableStateOf<ConnectionRecord?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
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
                    title = stringResource(R.string.settings_access),
                    icon = R.drawable.ic_smartphone,
                    detail =
                        stringResource(
                            if (places.storageAllowed) R.string.settings_access_on else R.string.settings_access_off,
                        ),
                    onClick = context::openFilesAccess,
                )
                SectionTitle(R.string.security_title)
                Row(
                    title = stringResource(R.string.security_row),
                    icon = R.drawable.ic_lock,
                    detail = stringResource(if (lock.enabled) R.string.security_on else R.string.security_off),
                    onClick = onSecurity,
                )
                BackgroundRows(ferry) { problem = it }
                SectionTitle(R.string.settings_connections)
                if (places.connections.isEmpty()) Note(stringResource(R.string.settings_none))
            }
            items(places.connections.values.sortedBy { it.name.lowercase() }, key = { it.id }) { connection ->
                Row(
                    title = connection.name,
                    icon = R.drawable.ic_dns,
                    detail = connection.stateWords() ?: connection.kind.words(),
                    onClick = { nav.navigate(ConnectionRoute(connection.id)) },
                    trailing = {
                        SymbolButton(R.drawable.ic_delete, R.string.remove) { removing = connection }
                    },
                )
            }
            item {
                SectionTitle(R.string.git_repositories)
                Row(
                    title = stringResource(R.string.git_section),
                    icon = R.drawable.ic_fork_right,
                    detail = stringResource(R.string.git_section_line),
                    onClick = onGit,
                )
                Row(
                    title = stringResource(R.string.quick_title),
                    icon = R.drawable.ic_sync,
                    detail = stringResource(R.string.quick_line),
                    onClick = onOneTap,
                )
                FileRows(ferry) { problem = it }
                SectionTitle(R.string.settings_about)
                Row(
                    title = stringResource(R.string.help),
                    icon = R.drawable.ic_help,
                    detail = stringResource(R.string.help_line),
                    onClick = onHelp,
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
                    onClick = onAcknowledgements,
                )
            }
        }
    }
    removing?.let { connection ->
        ConfirmDialog(
            title = stringResource(R.string.connection_remove_title, connection.name),
            body =
                if (connection.kind == ConnectionKind.GOOGLE_DRIVE) {
                    val on = places.all.count { it.connectionId == connection.id && !it.hidden }
                    pluralStringResource(R.plurals.drive_disconnect_body, on, on)
                } else {
                    stringResource(R.string.connection_remove_body)
                },
            confirm = stringResource(R.string.remove),
            destructive = true,
            onDismiss = { removing = null },
        ) {
            scope.launch {
                runCatching { ferry.drive.remove(connection) }.onFailure { problem = it.problem() }
                ferry.places.reload()
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}

/** What Ferry may do with nobody there. The system's own pages change it; coming back shows what they say. */
@Composable
private fun BackgroundRows(
    ferry: Ferry,
    onProblem: (Problem) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var tells by remember { mutableStateOf(Notices.isAllowed(context)) }
    var awake by remember { mutableStateOf(context.runsWhileAsleep()) }
    var finished by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        tells = Notices.isAllowed(context)
        awake = context.runsWhileAsleep()
        onPauseOrDispose {}
    }
    LaunchedEffect(Unit) { quietly { finished = ferry.core.settingBool(TELL_FINISHED) } }
    SectionTitle(R.string.settings_background)
    Row(
        title = stringResource(R.string.settings_notices),
        icon = R.drawable.ic_info,
        detail = stringResource(if (tells) R.string.settings_notices_on else R.string.settings_notices_off),
        onClick = context::openNotificationSettings,
    )
    if (tells) {
        Row(
            title = stringResource(R.string.settings_finished),
            icon = R.drawable.ic_check,
            onClick = {
                val on = !finished
                scope.launch {
                    runCatching { ferry.core.setSettingBool(TELL_FINISHED, on) }
                        .onSuccess { finished = on }
                        .onFailure { onProblem(it.problem()) }
                }
            },
            trailing = { Switch(finished, onCheckedChange = null) },
        )
    }
    Row(
        title = stringResource(R.string.settings_asleep),
        icon = R.drawable.ic_schedule,
        detail = stringResource(if (awake) R.string.settings_asleep_on else R.string.settings_asleep_off),
        onClick = if (awake) null else ({ context.startActivity(context.batteryRequest()) }),
    )
    HelpLink(HelpTopic.BACKGROUND, words = R.string.help_background)
}

private const val TELL_FINISHED = "notify.run_finished"
