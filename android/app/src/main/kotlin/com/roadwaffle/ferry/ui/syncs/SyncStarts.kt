package com.roadwaffle.ferry.ui.syncs

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.SyncStart
import com.roadwaffle.ferry.runtime.areOffLocalNetwork
import com.roadwaffle.ferry.runtime.ends
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.wide.LocalShell
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.VaultStatus

/** What the one main button of a sync says. */
@Composable
internal fun SyncStart.words(): String =
    when (this) {
        SyncStart.Stop -> stringResource(R.string.stop)
        SyncStart.Review -> stringResource(R.string.sync_review_changes)
        SyncStart.Run -> stringResource(R.string.sync_now)
        is SyncStart.Moving -> stringResource(if (isStuck) R.string.move_again else R.string.status_moving)
        SyncStart.TurnOn -> stringResource(R.string.sync_turn_on)
        is SyncStart.Unlock -> stringResource(R.string.quick_unlock, vault.vault.name)
    }

internal val SyncStart.icon: Int
    get() =
        when (this) {
            SyncStart.Stop -> R.drawable.ic_stop
            SyncStart.Review -> R.drawable.ic_warning
            SyncStart.Run, SyncStart.TurnOn -> R.drawable.ic_sync
            is SyncStart.Moving -> R.drawable.ic_refresh
            is SyncStart.Unlock -> R.drawable.ic_lock_open
        }

/**
 * Does what that button says, from wherever it is. It asks for the local network first where Android wants that. It
 * belongs to a screen and not to a menu, which is gone by the time a question would show.
 */
@Composable
internal fun rememberSyncStarter(ferry: Ferry): (SyncOverview, SyncStart) -> Unit {
    val all = rememberSyncsStarter(ferry)
    return { sync, start -> all(listOf(sync to start)) }
}

/** The same for several at once: those that can run do, and only where none can is the first one asked about. */
@Composable
internal fun rememberSyncsStarter(ferry: Ferry): (List<Pair<SyncOverview, SyncStart>>) -> Unit {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val withNetwork = rememberLocalNetwork()
    val unlock = vaultOpener()
    return { syncs ->
        val starts = syncs.filter { it.second == SyncStart.Run }.ifEmpty { syncs.take(1) }
        val work = {
            for ((sync, start) in starts) {
                val id = sync.sync.id
                ferry.quick.act(id, start) { unlock(it, id) }
            }
        }
        val reaches =
            starts.any { (sync, start) ->
                (start == SyncStart.Run || start == SyncStart.TurnOn) && !places.areOffLocalNetwork(sync.ends)
            }
        if (reaches) withNetwork(work) else work()
    }
}

/** Asks for a vault, over the screen one is on, and comes back to it; a sync that is named runs then. */
@Composable
internal fun vaultOpener(): (VaultStatus, Long?) -> Unit {
    val task = LocalShell.current.task
    return { status, syncId ->
        val inside = status.vault.locationId
        task.navigate(
            UnlockVaultRoute(inside ?: status.vault.storageLocationId, "", runs = syncId, stays = true),
        )
    }
}
