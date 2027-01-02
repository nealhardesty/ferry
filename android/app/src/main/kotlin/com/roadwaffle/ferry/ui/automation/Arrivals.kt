package com.roadwaffle.ferry.ui.automation

import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.UnlockVaultRoute
import com.roadwaffle.ferry.ui.wide.Place
import com.roadwaffle.ferry.ui.wide.Shell
import kotlinx.coroutines.flow.first

/**
 * Asks for a vault's password, over whatever is on screen, or shows the vault when it is open. It is only ever
 * the person who unlocks it: this brings up the screen and nothing more. Whether there is such a vault.
 */
internal suspend fun Shell.openVault(
    ferry: Ferry,
    to: Destination.Vault,
): Boolean {
    val places = ferry.places.state.first { it.loaded }
    val vault = places.vaults.firstOrNull { it.vault.id == to.id } ?: return false
    val inside = vault.vault.locationId
    if (vault.unlocked && inside != null) {
        show(Place.Folder(inside, ""))
    } else {
        // One that was never open has no inside yet: it is then named by where its files are.
        val at = inside ?: vault.vault.storageLocationId
        task.navigate(UnlockVaultRoute(at, "", byApp = to.byApp)) { launchSingleTop = true }
    }
    return true
}

/** Shows a favorite folder. Whether it is still one. */
internal suspend fun Shell.openFavorite(
    ferry: Ferry,
    to: Destination.Favorite,
): Boolean {
    val favorite =
        ferry.places.state
            .first { it.loaded }
            .favourites
            .firstOrNull { it.id == to.id && it.isFolder }
            ?: return false
    return openLinked(ferry, Destination.Folder(favorite.locationId, favorite.path))
}
