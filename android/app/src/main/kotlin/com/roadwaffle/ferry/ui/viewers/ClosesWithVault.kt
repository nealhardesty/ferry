package com.roadwaffle.ferry.ui.viewers

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.runtime.Ferry
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.LockReason

/**
 * Leaves a screen that shows something out of a vault as soon as the vault locks, whatever locked it
 * (SPEC §10.5). Returns whether it did: the screen draws nothing from then on, not even while it goes.
 */
@Composable
fun closesWithVault(
    ferry: Ferry,
    locationId: Long,
    isFile: Boolean,
    onClose: () -> Unit,
): Boolean {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    var closed by remember(locationId) { mutableStateOf(false) }
    val close by rememberUpdatedState(onClose)

    fun leave(reason: LockReason?) {
        if (closed) return
        closed = true
        if (isFile && reason != null) ferry.vaultFiles.closedBy(locationId, reason)
        close()
    }
    LaunchedEffect(locationId) {
        ferry.events.collect {
            if (it is Event.VaultLocked && ferry.vaultFiles.inside(it.vaultId) == locationId) leave(it.reason)
        }
    }
    // It locked while this screen was under another, or before Ferry was started again.
    val locked = places.vaults.any { it.vault.locationId == locationId && !it.unlocked }
    LaunchedEffect(locked) { if (locked) leave(null) }
    return closed || locked
}
