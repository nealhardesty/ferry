package com.roadwaffle.ferry.ui.syncs

import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.QuickNotice
import com.roadwaffle.ferry.runtime.QuickOffer
import com.roadwaffle.ferry.runtime.QuickPlace
import com.roadwaffle.ferry.runtime.QuickSync
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.ends
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.SyncStatus
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.SyncOverview
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** What a folder's menu says of syncing it (SPEC §16.2, "One tap"). Each entry does what it says, there and then. */
@Composable
fun QuickSyncItems(
    ferry: Ferry,
    locationId: Long,
    path: String,
    onDismiss: () -> Unit,
    /** Asks for the local network first, where Android wants that, and then does the work. */
    withNetwork: (() -> Unit) -> Unit,
    onChoose: () -> Unit,
    onUnlock: () -> Unit,
    /** Opens New Sync with this folder first and the other following it. */
    onMirror: (() -> Unit)? = null,
) {
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val quick by ferry.quick.state.collectAsStateWithLifecycle()

    val unlock = vaultOpener()

    /** Between places that cannot be on the local network there is nothing to ask. */
    fun reaching(
        ends: List<Long>,
        work: () -> Unit,
    ) = if (places.areOffLocalNetwork(ends)) work() else withNetwork(work)

    @Composable
    fun Entry(
        words: String,
        icon: Int,
        detail: String? = null,
        enabled: Boolean = true,
        work: () -> Unit,
    ) = DropdownMenuItem(
        text = {
            Column {
                Text(words, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (detail != null) {
                    Text(
                        detail,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        },
        onClick = {
            onDismiss()
            work()
        },
        leadingIcon = { Symbol(icon) },
        enabled = enabled,
    )

    /** What is on a server can come here one way: this phone follows it, and nothing goes back. */
    @Composable
    fun Mirror() {
        val location = places.location(locationId)
        if (onMirror == null || location?.kind != LocationKind.REMOTE) return
        val phone = places.known.firstOrNull(ferry.places::isWholePhone)?.name ?: return
        Entry(stringResource(R.string.mirror_to, phone), R.drawable.ic_arrow_forward, work = onMirror)
    }
    when (val offer = ferry.quick.offer(syncs, places, quick, locationId, path)) {
        is QuickOffer.SyncNow -> {
            val id = offer.sync.sync.id
            val ends = offer.sync.ends
            val detail = standing(syncs, offer.sync, offer.partOf)
            val start = SyncStart.of(offer.sync, syncs, places)
            val act = { ferry.quick.act(id, start) { unlock(it, id) } }
            Entry(start.words(), start.icon, detail, enabled = start.isOffered) {
                if (start == SyncStart.Run || start == SyncStart.TurnOn) reaching(ends, act) else act()
            }
            // A folder can be in more than one sync.
            if (!offer.partOf) {
                Entry(stringResource(R.string.quick_another), R.drawable.ic_add_circle, work = onChoose)
            }
        }

        is QuickOffer.Stop -> {
            Entry(
                stringResource(R.string.stop),
                R.drawable.ic_stop,
                stringResource(R.string.quick_syncing, offer.sync.sync.settings.name),
            ) { ferry.syncs.stop(offer.sync.sync.id) }
        }

        is QuickOffer.To -> {
            Entry(stringResource(R.string.quick_to, offer.label), R.drawable.ic_sync) {
                reaching(listOf(locationId, offer.place.locationId)) { ferry.quick.make(locationId, path, offer) }
            }
            Entry(stringResource(R.string.quick_another), R.drawable.ic_add_circle, work = onChoose)
            Mirror()
        }

        QuickOffer.Choose -> {
            Entry(stringResource(R.string.folder_sync), R.drawable.ic_sync, work = onChoose)
            Mirror()
        }

        is QuickOffer.Locked -> {
            Entry(
                stringResource(R.string.quick_unlock, offer.vault.vault.name),
                R.drawable.ic_lock_open,
                work = onUnlock,
            )
        }

        QuickOffer.FerrysOwn -> {
            Entry(stringResource(R.string.quick_own), R.drawable.ic_do_not_disturb_on, enabled = false) {}
        }

        QuickOffer.OnCard -> {
            Entry(stringResource(R.string.card_no_sync), R.drawable.ic_do_not_disturb_on, enabled = false) {}
        }

        is QuickOffer.HoldsASync -> {
            Entry(
                stringResource(R.string.quick_holds, offer.name),
                R.drawable.ic_do_not_disturb_on,
                enabled = false,
            ) {}
        }
    }
}

/** "Up to date · 5 minutes ago", after which sync it is part of. */
@Composable
private fun standing(
    syncs: SyncsState,
    sync: SyncOverview,
    partOf: Boolean,
): String {
    val status = syncs.status(sync)
    val title = stringResource(status.title())
    val ended = sync.lastRun?.endedMs?.takeIf { status != SyncStatus.NotRunYet && status != SyncStatus.NeedsApproval }
    val words = if (ended == null) title else stringResource(R.string.sync_ago, title, ago(LocalContext.current, ended))
    return if (partOf) stringResource(R.string.quick_part_of, sync.sync.settings.name, words) else words
}

/** What one tap did, at the foot of the screen: Options, and Cancel for as long as it is there. */
@Composable
fun QuickSyncBanner(
    ferry: Ferry,
    modifier: Modifier = Modifier,
    onOptions: (Long) -> Unit,
) {
    val state by ferry.quick.state.collectAsStateWithLifecycle()
    AnimatedContent(state.notice, modifier, label = "one tap") { notice ->
        if (notice == null) return@AnimatedContent
        Surface(
            Modifier
                .padding(horizontal = 12.dp)
                .widthIn(max = 560.dp)
                .testTag("quick-notice")
                .semantics { liveRegion = LiveRegionMode.Polite },
            shape = RoundedCornerShape(12.dp),
            color = MaterialTheme.colorScheme.inverseSurface,
            shadowElevation = 6.dp,
        ) {
            Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 4.dp)) {
                Text(
                    when (notice) {
                        is QuickNotice.Made -> stringResource(R.string.quick_made, notice.name, notice.label)
                        QuickNotice.Removed -> stringResource(R.string.quick_removed)
                    },
                    Modifier.padding(end = 8.dp, bottom = 8.dp),
                )
                if (notice is QuickNotice.Made) {
                    Row(Modifier.fillMaxWidth(), Arrangement.End, Alignment.CenterVertically) {
                        val tint = MaterialTheme.colorScheme.inversePrimary
                        TextButton({
                            ferry.quick.close()
                            onOptions(notice.syncId)
                        }) { Text(stringResource(R.string.options), color = tint) }
                        TextButton({ ferry.quick.cancel(notice.syncId) }) {
                            Text(stringResource(R.string.cancel), color = tint)
                        }
                    }
                }
            }
        }
    }
    ProblemDialog(state.problem, ferry.quick::problemSeen)
}

/** Settings › One-Tap Sync: where "Sync to …" in a folder's menu sends a folder. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuickSyncSettings(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val state by ferry.quick.state.collectAsStateWithLifecycle()
    // Not a server's list of shares, where no folder can be made.
    val offered =
        places.listed.filter {
            it.kind != LocationKind.VAULT && !places.isShareTop(it) &&
                !places.isOnCard(it.id)
        }

    @Composable
    fun Choice(
        place: QuickPlace?,
        title: String,
        icon: Int,
        detail: String? = null,
    ) = ListRow(
        title = title,
        icon = icon,
        detail = detail,
        onClick = { ferry.quick.choose(place) },
        trailing = { RadioButton(state.chosen == place, onClick = null) },
    )
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.quick_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("one-tap"), contentPadding = readable()) {
            item {
                SectionTitle(R.string.quick_where)
                Choice(
                    null,
                    stringResource(R.string.quick_last),
                    R.drawable.ic_history,
                    state.last?.takeIf { places.location(it.locationId) != null }?.let { QuickSync.label(places, it) }
                        ?: stringResource(R.string.quick_nowhere),
                )
            }
            items(offered, key = { it.id }) { place ->
                Choice(QuickPlace(place.id), places.name(place.id), place.icon(places))
            }
            item { Note(stringResource(R.string.quick_note)) }
        }
    }
}
