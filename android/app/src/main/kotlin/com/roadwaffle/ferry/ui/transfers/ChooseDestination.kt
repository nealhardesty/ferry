package com.roadwaffle.ferry.ui.transfers

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.syncs.FolderPicker
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RecentPlace

/** Where a copy, a move or a shared file goes: a location, then a folder in it. Favorites come first. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ChooseDestination(
    ferry: Ferry,
    title: String,
    /** What the button at the end says: "Copy Here". */
    confirm: String,
    onCancel: () -> Unit,
    /** Which locations can be chosen at all. */
    offers: (LocationRecord) -> Boolean = { true },
    /** What can be chosen besides a folder that is there. */
    above: (@Composable () -> Unit)? = null,
    /** The folder it opens in. Those above it, and then the list of places, are behind Back. */
    start: Place.Folder? = null,
    /** What goes there; `null` when it is only a folder that is asked for. */
    what: Placing? = null,
    onChoose: (Long, String) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var inside by rememberSaveable { mutableStateOf(start?.locationId) }
    var from by rememberSaveable { mutableStateOf(start?.path.orEmpty()) }

    fun isOffered(id: Long) = id !in places.away && places.location(id)?.let(offers) == true

    fun go(
        location: Long,
        path: String,
    ) {
        from = path
        inside = location
    }
    Surface(Modifier.fillMaxSize()) {
        inside?.let { location ->
            FolderPicker(
                ferry,
                location,
                onBack = { inside = null },
                start = from,
                confirm = confirm,
                onLocations = { inside = null },
                what = what,
            ) { path -> onChoose(location, path) }
            return@Surface
        }
        BackHandler(onBack = onCancel)
        val recent by produceState(emptyList<RecentPlace>()) {
            quietly { value = ferry.settings.recents(true, READ) }
        }
        Scaffold(topBar = {
            TopAppBar(title = { Text(title, maxLines = 1) }, navigationIcon = { BackButton(onCancel) })
        }) { padding ->
            LazyColumn(Modifier.padding(padding).testTag("destinations")) {
                if (above != null) item(key = "above") { above() }
                val folders = places.favourites.filter { it.isFolder && isOffered(it.locationId) }
                if (folders.isNotEmpty()) item { SectionTitle(R.string.home_favorites) }
                items(folders, key = { "favorite-${it.id}" }) { place ->
                    Row(
                        title = if (place.path.isEmpty()) places.name(place.locationId) else lastName(place.path),
                        icon = R.drawable.ic_star_filled,
                        detail = places.name(place.locationId),
                        onClick = { go(place.locationId, place.path) },
                    )
                }
                val marked = folders.map { it.locationId to it.path }.toSet()
                val last =
                    recent
                        .filter { it.path.isNotEmpty() && isOffered(it.locationId) }
                        .filter { (it.locationId to it.path) !in marked }
                        .take(RECENTS)
                if (last.isNotEmpty()) item { SectionTitle(R.string.home_recent_folders) }
                items(last, key = { "recent-${it.locationId}/${it.path}" }) { place ->
                    Row(
                        title = lastName(place.path),
                        icon = R.drawable.ic_folder,
                        detail = places.above(place.locationId, place.path),
                        onClick = { go(place.locationId, place.path) },
                    )
                }
                item { SectionTitle(R.string.home_locations) }
                items(places.listed.filter(offers), key = { it.id }) { location ->
                    Row(
                        title = location.name,
                        icon = location.icon(places),
                        onClick = { go(location.id, "") },
                    )
                }
            }
        }
    }
}

private const val RECENTS = 5

/** More than are shown: some of them are favorites, or on a card that is not in. */
private const val READ = 20u
