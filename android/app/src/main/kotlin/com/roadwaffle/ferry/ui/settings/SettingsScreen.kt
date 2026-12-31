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
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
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
    onAcknowledgements: () -> Unit,
) {
    val nav = LocalNavigator.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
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
                ThumbnailRows(ferry) { problem = it }
                SectionTitle(R.string.settings_about)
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
}

/** Whether small pictures are fetched from servers, and how much room they may take (SPEC §18). */
@Composable
private fun ThumbnailRows(
    ferry: Ferry,
    onProblem: (Problem) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var remote by remember { mutableStateOf<String?>(null) }
    var room by remember { mutableStateOf<Long?>(null) }
    var asks by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        quietly {
            remote = ferry.core.settingText(REMOTE_THUMBNAILS)
            room = ferry.core.settingInt(THUMBNAIL_ROOM)
        }
    }
    val fetches =
        listOf(
            "wifi" to stringResource(R.string.thumbnails_wifi),
            "always" to stringResource(R.string.thumbnails_always),
            "never" to stringResource(R.string.thumbnails_never),
        )
    val sizes = ROOMS.map { it * MEBIBYTE }.map { it to bytes(context, it.toULong()) }

    fun change(work: suspend () -> Unit) {
        scope.launch { runCatching { work() }.onFailure { onProblem(it.problem()) } }
    }
    SectionTitle(R.string.thumbnails_title)
    Row(
        title = stringResource(R.string.thumbnails_remote),
        icon = R.drawable.ic_image,
        detail = fetches.firstOrNull { it.first == remote }?.second.orEmpty(),
        onClick = { asks = REMOTE_THUMBNAILS },
    )
    Row(
        title = stringResource(R.string.thumbnails_room),
        icon = R.drawable.ic_smartphone,
        detail = room?.let { bytes(context, it.toULong()) }.orEmpty(),
        onClick = { asks = THUMBNAIL_ROOM },
    )
    Note(stringResource(R.string.thumbnails_note))
    when (asks) {
        REMOTE_THUMBNAILS -> {
            OneOf(R.string.thumbnails_remote, fetches, remote, { asks = null }) {
                change {
                    ferry.core.setSettingText(REMOTE_THUMBNAILS, it)
                    remote = it
                }
            }
        }

        THUMBNAIL_ROOM -> {
            OneOf(R.string.thumbnails_room, sizes, room, { asks = null }) {
                change {
                    ferry.core.setSettingInt(THUMBNAIL_ROOM, it)
                    room = it
                }
            }
        }
    }
}

private const val REMOTE_THUMBNAILS = "thumbnails.remote"
private const val THUMBNAIL_ROOM = "thumbnails.cache_bytes"
private const val MEBIBYTE = 1024L * 1024
private val ROOMS = listOf(100L, 250L, 500L, 1024L, 2048L)
private const val TELL_FINISHED = "notify.run_finished"
