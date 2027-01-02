package com.roadwaffle.ferry.ui.syncs

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.vaultAround
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.browse.locationDetail
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.transfers.ChooseDestination
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.oneLine
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncWarning

/** Three taps: this folder, with that one, Start Syncing. Everything else has a good default. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun NewSyncScreen(
    ferry: Ferry,
    startLocation: Long?,
    startPath: String,
    /** The other folder follows the first, and nothing goes back. */
    mirror: Boolean,
    onBack: () -> Unit,
    onAdd: () -> Unit,
    onStarted: (Long) -> Unit,
) {
    val both = stringResource(R.string.new_name_and)
    val model =
        viewModel {
            NewSyncModel(
                ferry.core,
                ferry.places,
                startLocation?.let { SyncFolder.Existing(it, startPath) },
                if (mirror) SyncMode.MIRROR else SyncMode.TWO_WAY,
            ) { one, two -> both.format(one, two) }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val sides = listOfNotNull(state.first, state.other).filterIsInstance<SyncFolder.Existing>()
    val withLocalNetwork = rememberLocalNetwork(needed = !places.areOffLocalNetwork(sides.map { it.locationId }))

    /** The location being looked into, and whether for the first folder. */
    var inside by remember { mutableStateOf<Pair<Long, Boolean>?>(null) }
    inside?.let { (location, forFirst) ->
        FolderPicker(ferry, location, onBack = { inside = null }) { path ->
            val folder = SyncFolder.Existing(location, path)
            if (forFirst) model.setFirst(folder) else model.setOther(folder)
            inside = null
        }
        return
    }
    var networks by rememberSaveable { mutableStateOf(false) }
    if (networks) {
        WifiNamesScreen(
            ferry,
            state.options.conditions
                ?.wifiNames
                .orEmpty(),
            { names -> model.setOptions { it.onNetworks(names) } },
        ) { networks = false }
        return
    }
    var all by rememberSaveable { mutableStateOf(false) }
    var skips by remember { mutableStateOf(false) }
    var adds by remember { mutableStateOf(false) }
    var names by remember { mutableStateOf(false) }
    if (adds) {
        ChooseDestination(
            ferry,
            title = stringResource(R.string.new_more),
            confirm = stringResource(R.string.picker_use),
            onCancel = { adds = false },
        ) { location, path ->
            model.addMore(SyncFolder.Existing(location, path))
            adds = false
        }
        return
    }
    val start = { knowing: Boolean ->
        withLocalNetwork {
            model.start(
                { id ->
                    ferry.syncs.run(id)
                    onStarted(id)
                },
                knowing,
            )
        }
    }
    val chosen = state.first as? SyncFolder.Existing
    if (skips && chosen != null) {
        SkipFolders(ferry, chosen, state.skipped, model::setSkipped) { skips = false }
        return
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.new_title)) },
                navigationIcon = { BackButton(onBack) },
                actions = { SymbolButton(R.drawable.ic_add, R.string.home_add_location, onClick = onAdd) },
            )
        },
        bottomBar = {
            if (state.first != null && state.other != null) {
                Button(
                    onClick = { start(false) },
                    modifier =
                        Modifier
                            .fillMaxWidth()
                            .navigationBarsPadding()
                            .padding(16.dp)
                            .testTag("start"),
                    enabled = !state.starting,
                ) { Text(stringResource(R.string.new_start)) }
            }
        },
    ) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("new-sync"), contentPadding = readable()) {
            item { SectionTitle(R.string.new_this) }
            side(ferry, places, state.first, taken = null, { model.setFirst(it) }) { inside = it to true }
            if (state.first != null) {
                item { SectionTitle(R.string.new_with) }
                side(ferry, places, state.other, taken = state.first, { model.setOther(it) }) { inside = it to false }
            }
            state.problem?.let { item { ProblemRow(it) } }
            if (state.first != null && state.other != null) {
                items(state.more) { ChosenRow(places, it, R.string.remove) { model.removeMore(it) } }
                item {
                    Row(
                        title = stringResource(R.string.new_more),
                        icon = R.drawable.ic_add_circle,
                        detail = stringResource(R.string.new_more_line),
                        onClick = { adds = true },
                    )
                    Row(
                        title = stringResource(R.string.form_name),
                        icon = R.drawable.ic_edit,
                        detail = model.name(places),
                        onClick = { names = true },
                    )
                }
                item { SectionTitle(R.string.new_how) }
                items(SyncMode.entries, key = { it.name }) { mode ->
                    Row(
                        title = stringResource(mode.title()),
                        icon = mode.icon(),
                        detail = stringResource(mode.oneLine()),
                        onClick = { model.setMode(mode) },
                        trailing = { RadioButton(mode == state.mode, onClick = null) },
                    )
                }
                item {
                    if (chosen != null) {
                        Row(
                            title = stringResource(R.string.skip_title),
                            icon = R.drawable.ic_visibility_off,
                            detail =
                                if (state.skipped.isEmpty()) {
                                    stringResource(R.string.skip_none)
                                } else {
                                    state.skipped.sorted().joinToString(", ")
                                },
                            onClick = { skips = true },
                        )
                    }
                    SectionTitle(R.string.when_title)
                    WhenRows(state.triggers, onChange = model::setTriggers)
                    Row(
                        title = stringResource(R.string.option_review),
                        icon = R.drawable.ic_list,
                        detail = stringResource(R.string.option_review_note),
                        modifier = Modifier.switched(state.options.reviewFirstRun),
                        onClick = { model.setOptions { it.copy(reviewFirstRun = !it.reviewFirstRun) } },
                        trailing = { Switch(state.options.reviewFirstRun, onCheckedChange = null) },
                    )
                    Note(stringResource(R.string.new_first_run))
                    Row(
                        title = stringResource(R.string.new_options),
                        icon = R.drawable.ic_settings,
                        detail = stringResource(R.string.new_options_line),
                        modifier = Modifier.testTag("all-options"),
                        onClick = { all = !all },
                        trailing = { Symbol(if (all) R.drawable.ic_expand_less else R.drawable.ic_expand_more) },
                    )
                    if (all) {
                        OptionRows(state.options, isNew = true, { networks = true }, model::setOptions)
                    }
                }
            }
        }
    }
    SharedFolders(ferry, state.shared, model::forgetShared) { start(true) }
    if (names) {
        NameDialog(
            stringResource(R.string.option_rename),
            stringResource(R.string.save),
            model.name(places),
            { names = false },
            label = R.string.form_name,
            onName = model::setName,
        )
    }
}

/** Another sync shares a folder with this one: allowed, and worth saying (SPEC §6.12). */
@Composable
internal fun SharedFolders(
    ferry: Ferry,
    shared: List<SyncWarning>,
    onDismiss: () -> Unit,
    onGo: () -> Unit,
) {
    if (shared.isEmpty()) return
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val another = stringResource(R.string.new_shared_other)
    val body = stringResource(R.string.new_shared_body)
    val names =
        shared
            .map {
                syncs
                    .sync(it.syncId)
                    ?.sync
                    ?.settings
                    ?.name ?: another
            }.distinct()
    ConfirmDialog(
        title = stringResource(R.string.new_shared, names.joinToString(", ")),
        body = body.format(places.name(shared.first().locationId)),
        confirm = stringResource(R.string.new_shared_go),
        onDismiss = onDismiss,
        onConfirm = onGo,
    )
}

/** The locations to choose from, or the one that was chosen. */
private fun LazyListScope.side(
    ferry: Ferry,
    places: PlacesState,
    chosen: SyncFolder?,
    taken: SyncFolder?,
    onChoose: (SyncFolder?) -> Unit,
    onInside: (Long) -> Unit,
) {
    if (chosen != null) {
        item { ChosenRow(places, chosen) { onChoose(null) } }
        return
    }
    val phoneIsTaken = taken is SyncFolder.New
    if (taken != null && !phoneIsTaken) {
        item(key = "new-folder") {
            if (places.storageAllowed) {
                Row(
                    title = stringResource(R.string.new_on_phone),
                    icon = R.drawable.ic_create_new_folder,
                    detail = stringResource(R.string.new_on_phone_body),
                    onClick = { onChoose(SyncFolder.New(hidden = false)) },
                )
            }
        }
    }
    val (cards, offered) = places.listed.partition { places.isOnCard(it.id) }
    items(offered, key = { "${taken != null}-${it.id}" }) { location ->
        LocationChoice(ferry, places, location, taken, onChoose) { onInside(location.id) }
    }
    if (cards.isNotEmpty()) item(key = "${taken != null}-cards") { Note(stringResource(R.string.card_no_sync)) }
    if (taken != null && !phoneIsTaken) {
        item(key = "hidden-folder") {
            Row(
                title = stringResource(R.string.new_hidden),
                icon = R.drawable.ic_visibility_off,
                detail = stringResource(R.string.new_hidden_body),
                onClick = { onChoose(SyncFolder.New(hidden = true)) },
            )
        }
    }
}

@Composable
private fun LocationChoice(
    ferry: Ferry,
    places: PlacesState,
    location: LocationRecord,
    taken: SyncFolder?,
    onChoose: (SyncFolder) -> Unit,
    onInside: () -> Unit,
) {
    val whole = SyncFolder.Existing(location.id, "")
    val onlyShares = places.isShareTop(location)
    val locked = places.vaultAround(location.id)?.takeIf { !it.unlocked }
    val unlock = vaultOpener()
    // The whole of a phone's storage is never what somebody means to sync.
    val onlyInside = onlyShares || whole == taken || location.isWholePhone(ferry)
    Row(
        title = location.name,
        icon = location.icon(places),
        detail =
            when {
                locked != null -> stringResource(R.string.new_locked)
                onlyShares -> stringResource(R.string.new_all_shares)
                whole == taken -> stringResource(R.string.new_taken)
                onlyInside -> stringResource(R.string.new_inside, location.name)
                else -> locationDetail(ferry, places, location)
            },
        onClick = {
            when {
                locked != null -> unlock(locked, null)
                onlyInside -> onInside()
                else -> onChoose(whole)
            }
        },
        trailing =
            if (locked != null) {
                { Symbol(R.drawable.ic_lock) }
            } else if (onlyInside) {
                {
                    Symbol(R.drawable.ic_chevron_right)
                }
            } else {
                { SymbolButton(R.drawable.ic_chevron_right, R.string.picker_title, onClick = onInside) }
            },
    )
}

private fun LocationRecord.isWholePhone(ferry: Ferry) = ferry.places.isWholePhone(this)

@Composable
private fun ChosenRow(
    places: PlacesState,
    chosen: SyncFolder,
    @StringRes words: Int = R.string.new_change,
    onChange: () -> Unit,
) {
    val title =
        when (chosen) {
            is SyncFolder.New -> {
                stringResource(if (chosen.hidden) R.string.new_hidden else R.string.new_on_phone)
            }

            is SyncFolder.Existing -> {
                if (chosen.path.isEmpty()) {
                    places.name(chosen.locationId)
                } else {
                    "${places.name(chosen.locationId)} › ${chosen.path}"
                }
            }
        }
    Row(
        title = title,
        icon = R.drawable.ic_folder,
        tint = MaterialTheme.colorScheme.primary,
        // The folder itself is at the end of its way.
        lines = Int.MAX_VALUE,
        trailing = { TextButton(onChange) { Text(stringResource(words)) } },
    )
}
