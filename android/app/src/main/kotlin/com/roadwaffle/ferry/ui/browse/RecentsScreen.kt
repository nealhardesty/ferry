package com.roadwaffle.ferry.ui.browse

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.ui.common.Drawing
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.BarButtons
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.RecentPlace

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RecentsScreen(
    ferry: Ferry,
    onOpen: (Long, String) -> Unit,
    onView: (Long, String) -> Unit,
) {
    val open = rememberPathOpener(ferry, onView, onOpen)
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var recents by remember { mutableStateOf<List<RecentPlace>?>(null) }
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    val kept = settings.values.filterKeys { it.startsWith("recents.") }
    LaunchedEffect(places, kept) {
        recents =
            runCatching { ferry.settings.recents(null, LIMIT) }.getOrDefault(emptyList())
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.nav_recents)) },
                navigationIcon = { BarButtons(onBack = null) },
                actions = {
                    if (!recents.isNullOrEmpty()) {
                        SymbolButton(R.drawable.ic_delete, R.string.recents_clear) {
                            scope.launch {
                                runCatching { ferry.core.clearRecents() }.onSuccess { recents = emptyList() }
                            }
                        }
                    }
                },
            )
        },
    ) { padding ->
        val list = recents ?: return@Scaffold
        if (list.isEmpty() && settings.loaded && !settings.isOn(Keys.RECENTS)) {
            return@Scaffold EmptyState(
                R.drawable.ic_history,
                stringResource(R.string.recents_off),
                stringResource(R.string.recents_off_advice),
                Modifier.padding(padding),
                stringResource(R.string.recents_keep),
            ) { ferry.launch { ferry.settings.set(Keys.RECENTS, "true") } }
        }
        if (list.isEmpty()) {
            return@Scaffold EmptyState(
                Drawing.WAKE,
                R.drawable.ic_history,
                stringResource(R.string.recents_none),
                stringResource(R.string.recents_none_advice),
                Modifier.padding(padding),
            )
        }
        LazyColumn(Modifier.padding(padding), contentPadding = readable()) {
            items(list, key = { "${it.locationId}/${it.path}" }) { recent ->
                val place = places.name(recent.locationId)
                var menu by remember { mutableStateOf(false) }
                Row(
                    title = lastName(recent.path).ifEmpty { place },
                    icon = if (recent.isFolder) R.drawable.ic_folder else symbolOf(recent.path),
                    detail = stringResource(R.string.home_state, place, ago(context, recent.openedMs)),
                    onLongClick = if (recent.isFolder) null else ({ menu = true }),
                    onClick = {
                        if (recent.isFolder) {
                            onOpen(recent.locationId, recent.path)
                        } else {
                            open(recent.locationId, recent.path)
                        }
                    },
                )
                ShowInFolder(menu, { menu = false }) { onOpen(recent.locationId, parentPath(recent.path)) }
            }
        }
    }
}

/** The most files and folders that Settings can keep, together. */
private const val LIMIT = 150u
