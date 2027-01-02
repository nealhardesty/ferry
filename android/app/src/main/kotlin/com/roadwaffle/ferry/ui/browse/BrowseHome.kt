package com.roadwaffle.ferry.ui.browse

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.runtime.VolumePath
import com.roadwaffle.ferry.runtime.startAgain
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.DriveAccountRoute
import com.roadwaffle.ferry.ui.TransfersRoute
import com.roadwaffle.ferry.ui.VaultSettingsRoute
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.common.openStorageSettings
import com.roadwaffle.ferry.ui.connections.stateWords
import com.roadwaffle.ferry.ui.drive.driveOf
import com.roadwaffle.ferry.ui.git.RepositoryRoute
import com.roadwaffle.ferry.ui.places.RemovalDialog
import com.roadwaffle.ferry.ui.transfers.TransfersButton
import com.roadwaffle.ferry.ui.vaults.settings
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.ui.wide.PanesButton
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.words.GitWords
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionState
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.VaultStatus

/** Favorites and locations: where every file is reached from (SPEC §16.4). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BrowseHome(
    ferry: Ferry,
    onOpen: (Long, String) -> Unit,
    onView: (Long, String) -> Unit,
    onAdd: () -> Unit,
) {
    val open = rememberRowOpener(ferry, onView, onOpen)
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.nav_browse)) },
                navigationIcon = { BarButtons(onBack = null) },
                actions = {
                    val shell = LocalShell.current
                    TransfersButton(ferry) { shell.task.navigate(TransfersRoute) }
                    PanesButton(shell)
                    SymbolButton(R.drawable.ic_add, R.string.home_add_location, onClick = onAdd)
                },
            )
        },
    ) { padding ->
        if (!places.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        val recent by rememberRecentFolders(ferry, places)
        val list = rememberLazyListState()
        LazyColumn(Modifier.padding(padding).takesPlaceDrops(list, places, recent, onOpen).testTag("browse"), list) {
            item(key = "waits") { WaitingForPlace() }
            item { SectionTitle(R.string.home_favorites) }
            if (places.favourites.isEmpty()) item { Note(stringResource(R.string.home_favorites_none)) }
            items(places.favourites, key = { "favorite-${it.id}" }) { favorite ->
                FavoriteRow(ferry, places, favorite, Modifier.animateItem(), onOpen) {
                    if (favorite.isFolder) {
                        onOpen(favorite.locationId, favorite.path)
                    } else {
                        open(ItemPlace(favorite.locationId, favorite.path))
                    }
                }
            }
            item { SectionTitle(R.string.home_locations) }
            if (!places.storageAllowed) {
                item {
                    Row(
                        title = stringResource(R.string.home_allow_title),
                        icon = R.drawable.ic_smartphone,
                        detail = stringResource(R.string.home_allow_body),
                        modifier = Modifier.testTag("allow-files"),
                        onClick = context::openFilesAccess,
                    )
                }
            }
            items(places.listed, key = { "location-${it.id}" }) { location ->
                val vault = places.vaults.firstOrNull { it.vault.locationId == location.id }
                LocationRow(ferry, places, location, vault) { onOpen(location.id, "") }
            }
            items(places.closed, key = { "closed-${it.id}" }) { drive ->
                val context = LocalContext.current
                Row(
                    title = drive.name,
                    icon = R.drawable.ic_usb,
                    detail = stringResource(R.string.card_start_again),
                    onClick = { context.startAgain() },
                )
            }
            if (places.listed.isEmpty() && places.storageAllowed) {
                item {
                    EmptyState(
                        drawing = Drawing.OPEN_WATER,
                        icon = R.drawable.ic_folder_open,
                        title = stringResource(R.string.home_none),
                        detail = stringResource(R.string.home_none_advice),
                        action = stringResource(R.string.home_add_location),
                        onAction = onAdd,
                    )
                }
            }
            recentFolders(places, recent, onOpen)
        }
    }
    GoneRow(
        ferry,
        places,
        R.string.folder_unfavorite,
        isListed = { gone -> places.favourites.any { it.locationId == gone.locationId && it.path == gone.path } },
    ) {
        ferry.core.removeFavourite(it.locationId, it.path)
        ferry.places.reload()
    }
}

@Composable
private fun LocationRow(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
    vault: VaultStatus?,
    onOpen: () -> Unit,
) {
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val repository = repositories.atLocation(location.id)
    var menu by remember { mutableStateOf(false) }
    Row(
        title = location.name,
        icon = location.icon(places),
        detail =
            when {
                vault != null -> stringResource(if (vault.unlocked) R.string.vault_unlocked else R.string.vault_locked)
                repository != null -> GitWords.place(LocalContext.current, repository, repositories)
                else -> locationDetail(ferry, places, location)
            },
        onLongClick = { menu = true },
        onClick = onOpen,
        trailing = {
            // The menu hangs from its button, not from the row.
            Box {
                SymbolButton(R.drawable.ic_more_vert, R.string.more) { menu = true }
                LocationMenu(ferry, location, vault, menu) { menu = false }
            }
        },
    )
}

/** What can be done to a location, and the questions that go with it. */
@Composable
fun LocationMenu(
    ferry: Ferry,
    location: LocationRecord,
    vault: VaultStatus?,
    shown: Boolean,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val nav = LocalNavigator.current
    val shell = LocalShell.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val connection = places.connections[location.connectionId]
    var renames by remember { mutableStateOf(false) }
    var removing by remember { mutableStateOf<Removing?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }

    fun attempt(work: suspend () -> Unit) {
        scope.launch {
            runCatching { work() }.onFailure { problem = it.problem() }
            ferry.places.reload()
        }
    }
    val drive = places.driveOf(location.id)
    val repositories by ferry.repositories.state.collectAsStateWithLifecycle()
    val repository = repositories.atLocation(location.id)
    DropdownMenu(shown, onDismiss) {
        DropdownMenuItem({ Text(stringResource(R.string.pane_open_other)) }, {
            onDismiss()
            shell.openOther(nav.area, Place.Folder(location.id, ""))
        })
        if (vault?.unlocked == true) {
            DropdownMenuItem({ Text(stringResource(R.string.vault_lock)) }, {
                onDismiss()
                attempt { ferry.core.lockVault(vault.vault.id) }
            })
        }
        if (vault != null) {
            DropdownMenuItem({ Text(stringResource(R.string.vault_settings)) }, {
                onDismiss()
                nav.navigate(VaultSettingsRoute(vault.vault.id))
            })
        }
        if (repository != null) {
            // Its name, and what removing it leaves, are among its own settings.
            DropdownMenuItem({ Text(stringResource(R.string.git_open_repository)) }, {
                onDismiss()
                nav.show(Place.Folder(location.id, ""))
                nav.navigate(RepositoryRoute(repository.id))
            })
            return@DropdownMenu
        }
        // A Drive signs in with its account, in a browser.
        if (connection != null && connection.kind != ConnectionKind.GOOGLE_DRIVE) {
            val refused = connection.state == ConnectionState.NEEDS_SIGN_IN
            DropdownMenuItem(
                { Text(stringResource(if (refused) R.string.connection_sign_in else R.string.connection_open)) },
                {
                    onDismiss()
                    nav.navigate(ConnectionRoute(connection.id))
                },
            )
        }
        if (drive != null) {
            DropdownMenuItem({ Text(stringResource(R.string.drive_account)) }, {
                onDismiss()
                nav.navigate(DriveAccountRoute(drive.id))
            })
        }
        if (location.kind == LocationKind.DEVICE && places.isOnCard(location.id)) {
            val context = LocalContext.current
            DropdownMenuItem({ Text(stringResource(R.string.card_eject)) }, {
                onDismiss()
                context.openStorageSettings()
            })
        }
        DropdownMenuItem({ Text(stringResource(R.string.rename)) }, {
            onDismiss()
            renames = true
        })
        DropdownMenuItem({
            Text(stringResource(if (vault == null) R.string.location_remove else R.string.removal_vault_ask))
        }, {
            onDismiss()
            removing = vault?.let { Removing.Vault(it.vault.id) } ?: Removing.Location(location.id)
        })
    }
    if (renames) {
        NameDialog(
            stringResource(R.string.location_rename_title),
            stringResource(R.string.save),
            location.name,
            onDismiss = { renames = false },
        ) { name ->
            attempt {
                if (vault == null) {
                    ferry.core.renameLocation(location.id, name)
                } else {
                    ferry.core.updateVault(vault.vault.id, vault.vault.settings(name = name), null)
                }
            }
        }
    }
    RemovalDialog(ferry, removing, { removing = null })
    ProblemDialog(problem, { problem = null })
}

@DrawableRes
fun LocationRecord.icon(places: PlacesState): Int =
    when (kind) {
        LocationKind.VAULT -> {
            R.drawable.ic_lock
        }

        LocationKind.REMOTE -> {
            when (places.connections[connectionId]?.kind) {
                ConnectionKind.SMB, ConnectionKind.SSH -> R.drawable.ic_dns
                else -> R.drawable.ic_cloud
            }
        }

        else -> {
            when {
                id in places.repositories -> R.drawable.ic_fork_right
                hidden -> R.drawable.ic_folder
                places.isOnCard(id) -> if (VolumePath.isUsb(path)) R.drawable.ic_usb else R.drawable.ic_sd_card
                else -> R.drawable.ic_smartphone
            }
        }
    }

/** Where it is, and what is wrong with it if anything is. A location that works says no more. */
@Composable
fun locationDetail(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
): String {
    val connection = places.connections[location.connectionId]
    if (location.id in places.away) return stringResource(R.string.card_away)
    val where =
        when {
            location.kind == LocationKind.VAULT -> stringResource(R.string.place_vault)
            connection != null -> connection.kind.words()
            ferry.places.isHiddenFromOthers(location) -> stringResource(R.string.place_hidden)
            places.isOnCard(location.id) -> stringResource(location.cardWords())
            else -> stringResource(R.string.place_on_device)
        }
    val state = connection?.stateWords() ?: return where
    return stringResource(R.string.home_state, where, state)
}

@StringRes
fun LocationRecord.cardWords(): Int = if (VolumePath.isUsb(path)) R.string.card_usb else R.string.card_sd

@Composable
fun ConnectionKind.words(): String =
    stringResource(
        when (this) {
            ConnectionKind.SMB -> R.string.kind_smb
            ConnectionKind.S3 -> R.string.kind_s3
            ConnectionKind.WEB_DAV -> R.string.kind_webdav
            ConnectionKind.GOOGLE_DRIVE -> R.string.kind_drive
            ConnectionKind.SSH -> R.string.kind_ssh
        },
    )
