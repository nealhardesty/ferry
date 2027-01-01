package com.roadwaffle.ferry.ui.places

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.browse.locationDetail
import com.roadwaffle.ferry.ui.browse.words
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.connections.stateWords
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.readable
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord

@Serializable data object PlacesRoute

@Serializable data class LocationRoute(
    val id: Long,
)

/** Every location and the connections they are on, to look at, change and remove (SPEC §16.2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlacesScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val nav = LocalNavigator.current
    val context = LocalContext.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val add = { nav.navigate(AddLocationRoute) }
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.settings_locations)) },
            navigationIcon = { BackButton(onBack) },
            actions = { SymbolButton(R.drawable.ic_add, R.string.home_add_location, onClick = add) },
        )
    }) { padding ->
        if (!places.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        val (device, others) = places.listed.partition { it.kind == LocationKind.DEVICE }
        val (vaults, servers) = others.partition { it.kind == LocationKind.VAULT }
        val open = { location: LocationRecord -> nav.navigate(LocationRoute(location.id)) }
        LazyColumn(Modifier.padding(padding).testTag("places"), contentPadding = readable()) {
            if (places.listed.isEmpty() && places.storageAllowed) {
                item {
                    EmptyState(
                        icon = R.drawable.ic_folder_open,
                        title = stringResource(R.string.home_none),
                        detail = stringResource(R.string.home_none_advice),
                        action = stringResource(R.string.home_add_location),
                        onAction = add,
                    )
                }
            }
            if (!places.storageAllowed) {
                item(key = "access") {
                    SectionTitle(R.string.places_on_device)
                    Row(
                        title = stringResource(R.string.home_allow_title),
                        icon = R.drawable.ic_smartphone,
                        detail = stringResource(R.string.home_allow_body),
                        onClick = context::openFilesAccess,
                    )
                }
            } else if (device.isNotEmpty()) {
                item(key = "device") { SectionTitle(R.string.places_on_device) }
            }
            locations(ferry, places, device, open)
            if (servers.isNotEmpty()) item(key = "servers") { SectionTitle(R.string.places_servers) }
            locations(ferry, places, servers, open)
            if (vaults.isNotEmpty()) item(key = "vaults") { SectionTitle(R.string.places_vaults) }
            locations(ferry, places, vaults, open)
            val connections = places.connections.values.sortedBy { it.name.lowercase() }
            if (connections.isEmpty()) return@LazyColumn
            item(key = "connections") {
                SectionTitle(R.string.places_connections)
                Note(stringResource(R.string.places_connections_note))
            }
            items(connections, key = { "connection-${it.id}" }) { connection ->
                val wrong = connection.stateWords()
                Row(
                    title = connection.name,
                    icon = if (wrong == null) R.drawable.ic_dns else R.drawable.ic_warning,
                    modifier = Modifier.testTag("connection-row"),
                    detail = wrong ?: connection.kind.words(),
                    onClick = { nav.navigate(ConnectionRoute(connection.id)) },
                )
            }
        }
    }
}

private fun LazyListScope.locations(
    ferry: Ferry,
    places: PlacesState,
    shown: List<LocationRecord>,
    onOpen: (LocationRecord) -> Unit,
) = items(shown, key = { it.id }) { location ->
    val vault = places.vaults.firstOrNull { it.vault.locationId == location.id }
    Row(
        title = location.name,
        icon = location.icon(places),
        modifier = Modifier.testTag("location-row"),
        detail =
            if (vault == null) {
                locationDetail(ferry, places, location)
            } else {
                stringResource(if (vault.unlocked) R.string.vault_unlocked else R.string.vault_locked)
            },
        onClick = { onOpen(location) },
    )
}
