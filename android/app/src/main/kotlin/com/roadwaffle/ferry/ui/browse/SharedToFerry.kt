package com.roadwaffle.ferry.ui.browse

import android.content.Context
import android.widget.Toast
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.Parcel
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.transfers.Placing
import com.roadwaffle.ferry.ui.wide.AwayFromFold
import com.roadwaffle.ferry.ui.wide.Card
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.delay

/** Asks where files go when another app shared them, then brings them in. They wait until somebody says. */
@Composable
fun SharedToFerry(ferry: Ferry) {
    val parcels by Inbox.pending.collectAsStateWithLifecycle()
    val coming by Inbox.coming.collectAsStateWithLifecycle()
    val putOff by Inbox.putOff.collectAsStateWithLifecycle()
    val problem by Inbox.problem.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    ProblemDialog(problem, { Inbox.problem.value = null })
    if (coming > 0) return Coming()
    val parcel = parcels.firstOrNull() ?: return
    if (putOff || !places.loaded) return
    key(parcel.folder) { Ask(ferry, places, parcel) }
}

@Composable
private fun Ask(
    ferry: Ferry,
    places: PlacesState,
    parcel: Parcel,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val count = parcel.files.size
    var asks by remember { mutableStateOf(false) }
    val last = remember { LastPlace(context) }
    Card(shown = true, onDismiss = { asks = true }) {
        ChooseDestination(
            ferry,
            title = pluralStringResource(R.plurals.share_in_title, count, count),
            confirm = stringResource(R.string.share_in_here),
            onCancel = { asks = true },
            start = last.read(places),
            what = Placing(null),
        ) { location, folder ->
            try {
                Inbox.send(parcel) { ferry.transfers.bringIn(it, location, folder) }
                last.keep(places, Place.Folder(location, folder))
                val name = if (folder.isEmpty()) places.name(location) else lastName(folder)
                val words = resources.getQuantityString(R.plurals.share_in_saving, count, count, name)
                Toast.makeText(context, words, Toast.LENGTH_SHORT).show()
            } catch (error: Exception) {
                // It still waits, and this stays open for another place.
                Inbox.problem.value = error.problem()
            }
        }
    }
    if (asks) {
        AlertDialog(
            onDismissRequest = { asks = false },
            confirmButton = {
                TextButton({
                    asks = false
                    Inbox.putOff.value = true
                }) { Text(stringResource(R.string.share_in_later)) }
            },
            dismissButton = {
                TextButton({
                    asks = false
                    Inbox.discard(parcel)
                }) { Text(stringResource(R.string.share_in_discard), color = MaterialTheme.colorScheme.error) }
            },
            title = {
                AwayFromFold()
                Text(stringResource(R.string.share_in_keep))
            },
            text = { Text(stringResource(R.string.share_in_keep_body)) },
        )
    }
}

/** While a large file is copied from the other app. What is there in a moment is not announced. */
@Composable
private fun Coming() {
    var shown by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(MOMENT_MS)
        shown = true
    }
    if (!shown) return
    AlertDialog(
        onDismissRequest = {},
        confirmButton = { TextButton(Inbox::stop) { Text(stringResource(R.string.stop)) } },
        title = { Text(stringResource(R.string.share_in_coming)) },
        text = { LinearProgressIndicator() },
    )
}

private const val MOMENT_MS = 700L

/** On the list of places: what was put off, for whoever is ready now. */
@Composable
internal fun WaitingForPlace() {
    val parcels by Inbox.pending.collectAsStateWithLifecycle()
    val count = parcels.sumOf { it.files.size }
    if (count == 0) return
    Row(
        title = pluralStringResource(R.plurals.share_in_waits, count, count),
        icon = R.drawable.ic_share,
        detail = stringResource(R.string.share_in_waits_body),
        onClick = { Inbox.putOff.value = false },
    )
}

/** The folder the last thing from another app went to. Never one in a vault, whose names are not kept (SPEC §10.5). */
private class LastPlace(
    context: Context,
) {
    private val kept = context.getSharedPreferences("shared", Context.MODE_PRIVATE)

    fun read(places: PlacesState): Place.Folder? =
        Place.of(kept.getString(KEY, null))?.let { it as? Place.Folder }?.takeIf { there ->
            places.listed.any { it.id == there.locationId } && places.mayRemember(there.locationId)
        }

    fun keep(
        places: PlacesState,
        place: Place.Folder,
    ) {
        if (places.mayRemember(place.locationId)) kept.edit { putString(KEY, place.text) }
    }

    private companion object {
        const val KEY = "last"
    }
}
