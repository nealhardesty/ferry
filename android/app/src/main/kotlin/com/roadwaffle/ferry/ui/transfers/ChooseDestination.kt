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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.syncs.FolderPicker
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.LocationRecord

/** Where a copy, a move or a shared file goes: a location, then a folder in it. Favorites come first. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChooseDestination(
    ferry: Ferry,
    title: String,
    /** What the button at the end says: "Copy Here". */
    confirm: String,
    onCancel: () -> Unit,
    /** Which locations can be chosen at all. */
    offers: (LocationRecord) -> Boolean = { true },
    /** What can be chosen besides a folder that is there. */
    above: (@Composable () -> Unit)? = null,
    onChoose: (Long, String) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var inside by rememberSaveable { mutableStateOf<Long?>(null) }
    var start by rememberSaveable { mutableStateOf("") }
    Surface(Modifier.fillMaxSize()) {
        inside?.let { location ->
            FolderPicker(ferry, location, onBack = { inside = null }, start = start, confirm = confirm) { path ->
                onChoose(location, path)
            }
            return@Surface
        }
        BackHandler(onBack = onCancel)
        Scaffold(topBar = {
            TopAppBar(title = { Text(title, maxLines = 1) }, navigationIcon = { BackButton(onCancel) })
        }) { padding ->
            LazyColumn(Modifier.padding(padding).testTag("destinations")) {
                if (above != null) item(key = "above") { above() }
                val folders =
                    places.favourites.filter { place ->
                        place.isFolder && place.locationId !in places.away &&
                            places.location(place.locationId)?.let(offers) == true
                    }
                if (folders.isNotEmpty()) item { SectionTitle(R.string.home_favorites) }
                items(folders, key = { "favorite-${it.id}" }) { place ->
                    Row(
                        title = if (place.path.isEmpty()) places.name(place.locationId) else lastName(place.path),
                        icon = R.drawable.ic_star_filled,
                        detail = places.name(place.locationId),
                        onClick = {
                            start = place.path
                            inside = place.locationId
                        },
                    )
                }
                item { SectionTitle(R.string.home_locations) }
                items(places.listed.filter(offers), key = { it.id }) { location ->
                    Row(
                        title = location.name,
                        icon = location.icon(places),
                        onClick = {
                            start = ""
                            inside = location.id
                        },
                    )
                }
            }
        }
    }
}
