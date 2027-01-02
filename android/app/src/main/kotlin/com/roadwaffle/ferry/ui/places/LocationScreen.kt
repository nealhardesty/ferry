package com.roadwaffle.ferry.ui.places

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.runtime.ends
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.VaultSettingsRoute
import com.roadwaffle.ferry.ui.browse.cardWords
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import com.roadwaffle.ferry.ui.vaults.settings
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.StorageUsage

/** One location: its name, where it is, how full it is, what uses it, and the way out of Ferry (SPEC §16.2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LocationScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
) {
    val nav = LocalNavigator.current
    val scope = rememberCoroutineScope()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val location = places.location(id)
    val vault = places.vaults.firstOrNull { it.vault.locationId == id }
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val repository = repositories.atLocation(id)
    var renames by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<Removing?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(location?.name.orEmpty(), maxLines = 1) },
            navigationIcon = { BackButton(onBack) },
        )
    }) { padding ->
        if (location == null) {
            if (places.loaded) {
                EmptyState(
                    R.drawable.ic_folder_open,
                    stringResource(R.string.location_gone),
                    null,
                    Modifier.padding(padding),
                )
            } else {
                Waiting(Modifier.padding(padding))
            }
            return@Scaffold
        }
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("location"),
        ) {
            if (repository == null) {
                Row(
                    title = stringResource(R.string.rename),
                    icon = R.drawable.ic_edit,
                    detail = location.name,
                    onClick = { renames = true },
                )
            }
            Where(ferry, places, location)
            FolderWayRow(ferry, location)
            Space(ferry, location)
            UsedBy(ferry, places, location)
            if (id in places.away) {
                Note(stringResource(R.string.card_away_title, location.name))
            } else {
                Button(
                    { nav.show(Place.Folder(id, "")) },
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                ) { Text(stringResource(R.string.location_open)) }
            }
            when {
                repository != null -> {
                    Row(
                        title = stringResource(R.string.git_open_repository),
                        icon = R.drawable.ic_fork_right,
                        onClick = { nav.navigate(RepositoryRoute(repository.id)) },
                    )
                }

                vault != null -> {
                    Row(
                        title = stringResource(R.string.vault_settings),
                        icon = R.drawable.ic_lock,
                        onClick = { nav.navigate(VaultSettingsRoute(vault.vault.id)) },
                    )
                }

                else -> {}
            }
            // A repository is taken out of Ferry on its own page, which says what stays of it.
            if (repository == null) {
                OutlinedButton(
                    { removing = vault?.let { Removing.Vault(it.vault.id) } ?: Removing.Location(id) },
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag("location-remove"),
                ) {
                    Text(
                        stringResource(if (vault == null) R.string.location_remove else R.string.removal_vault_ask),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                Note(stringResource(R.string.location_removal_note))
            }
        }
    }
    if (renames && location != null) {
        NameDialog(
            stringResource(R.string.location_rename_title),
            stringResource(R.string.save),
            location.name,
            onDismiss = { renames = false },
        ) { name ->
            scope.launch {
                runCatching {
                    if (vault == null) {
                        ferry.core.renameLocation(id, name)
                    } else {
                        ferry.core.updateVault(vault.vault.id, vault.vault.settings(name = name), null)
                    }
                }.onFailure { problem = it.problem() }
                ferry.places.reload()
            }
        }
    }
    RemovalDialog(ferry, removing, { removing = null }, onRemoved = onBack)
    ProblemDialog(problem, { problem = null })
}

@Composable
private fun Where(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
) {
    val nav = LocalNavigator.current
    val connection = places.connections[location.connectionId]
    SectionTitle(R.string.location_where)
    Row(
        title = stringResource(R.string.location_kind),
        icon = location.icon(places),
        detail =
            stringResource(
                when {
                    location.id in places.repositories -> R.string.location_kind_repository
                    location.kind == LocationKind.VAULT -> R.string.location_kind_vault
                    location.kind == LocationKind.REMOTE -> R.string.location_kind_remote
                    ferry.places.isHiddenFromOthers(location) -> R.string.location_kind_hidden
                    places.isOnCard(location.id) -> location.cardWords()
                    else -> R.string.location_kind_device
                },
            ),
    )
    if (connection != null) {
        Row(
            title = stringResource(R.string.location_on),
            icon = R.drawable.ic_dns,
            detail = connection.name,
            onClick = { nav.navigate(ConnectionRoute(connection.id)) },
        )
    }
    if (location.kind != LocationKind.VAULT) {
        Row(
            title = stringResource(R.string.location_folder),
            icon = R.drawable.ic_folder,
            detail = location.path.ifEmpty { stringResource(R.string.location_top) },
        )
    }
    var writable by remember { mutableStateOf(true) }
    LaunchedEffect(location) { quietly { writable = ferry.core.isWritable(location.id) } }
    if (!writable) Note(stringResource(R.string.location_read_only))
}

/** Only where the storage says it: many servers do not, and that is no failure. */
@Composable
private fun Space(
    ferry: Ferry,
    location: LocationRecord,
) {
    val context = LocalContext.current
    var usage by remember { mutableStateOf<StorageUsage?>(null) }
    LaunchedEffect(location.id) { quietly { usage = ferry.core.locationUsage(location.id) } }
    val total = usage?.total?.takeIf { it > 0u } ?: return
    val used = usage?.used ?: usage?.available?.let { total - minOf(it, total) } ?: return
    SectionTitle(R.string.location_space)
    Note(stringResource(R.string.location_space_used, bytes(context, used), bytes(context, total)))
    LinearProgressIndicator(
        { (used.toDouble() / total.toDouble()).toFloat().coerceIn(0f, 1f) },
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
    )
}

@Composable
private fun UsedBy(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
) {
    val nav = LocalNavigator.current
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val within =
        places.all
            .filter { it.id == location.id || it.parentLocationId == location.id }
            .map { it.id }
            .toSet()
    val using = syncs.syncs.filter { sync -> sync.ends.any { it in within } }
    val vaults = places.vaults.filter { it.vault.storageLocationId in within }
    if (using.isEmpty() && vaults.isEmpty()) return
    SectionTitle(R.string.location_used_by)
    using.forEach { sync ->
        Row(
            title = sync.sync.settings.name,
            icon = R.drawable.ic_sync,
            onClick = { nav.show(Place.Sync(sync.sync.id)) },
        )
    }
    vaults.forEach { vault ->
        Row(
            title = vault.vault.name,
            icon = R.drawable.ic_lock,
            onClick = vault.vault.locationId?.let { { nav.navigate(LocationRoute(it)) } },
        )
    }
}
