package com.roadwaffle.ferry.ui.drive

import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.DriveSignIns
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.Selection
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.words.Problem
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionState
import uniffi.ferry_ffi.ItemKind

/** The Drive connection a location is on, a sync's own folder included. */
fun PlacesState.driveOf(locationId: Long): ConnectionRecord? =
    connections[location(locationId)?.connectionId]?.takeIf { it.kind == ConnectionKind.GOOGLE_DRIVE }

/** Drive keeps what is deleted in a trash of its own (SPEC §8.5); no other place does. */
@StringRes
fun Ferry.deleteWords(what: Selection): Int =
    when {
        places.state.value.driveOf(what.locationId) == null -> R.string.folder_delete_body
        what.paths.size == 1 -> R.string.drive_delete_body
        else -> R.string.drive_delete_body_many
    }

/** A Google document or a shortcut has no content to read: Google's own page shows it. Whether this was one. */
fun Context.openedInDrive(
    ferry: Ferry,
    item: BrowseItem,
): Boolean {
    val id = item.storeId
    if (id == null || !isDrivePage(ferry.places.state.value, item)) return false
    return openPage(DriveSignIns.page(id))
}

fun isDrivePage(
    places: PlacesState,
    item: BrowseItem,
): Boolean =
    (item.kind == ItemKind.OTHER || item.kind == ItemKind.LINK) && !item.isDamaged &&
        places.driveOf(item.locationId) != null

/** A Drive has no user name or password to check: an ended sign-in is said as what it is. */
fun PlacesState.driveWords(
    locationId: Long,
    problem: Problem,
): Problem {
    val drive = driveOf(locationId) ?: return problem
    if (!needsSignIn(drive, problem)) return problem
    return problem.copy(headline = R.string.drive_fault_expired, advice = R.string.drive_fault_expired_advice)
}

/**
 * What of a selection can be copied, moved or shared: a Google document and a shortcut have no content, and the
 * core refuses to carry them, within one Drive too. They can be opened in the browser, renamed and deleted.
 */
fun PlacesState.withContent(items: List<BrowseItem>): List<BrowseItem> = items.filterNot { isDrivePage(this, it) }

/** While things are being ticked: how many of them Copy, Move and Share would leave out. */
@Composable
fun LeftOut(
    places: PlacesState,
    picked: List<BrowseItem>,
) {
    val left = picked.size - places.withContent(picked).size
    // With nothing else ticked those are not offered, and there is nothing to say.
    if (left == 0 || left == picked.size) return
    Note(pluralStringResource(R.plurals.drive_left_out, left, left), Modifier.testTag("left-out"))
}

/** In a folder that Google no longer lets Ferry read: the way to sign in again. */
@Composable
fun DriveSignInHere(
    places: PlacesState,
    locationId: Long,
    problem: Problem,
    onAccount: (Long) -> Unit,
) {
    val drive = places.driveOf(locationId) ?: return
    if (!needsSignIn(drive, problem)) return
    Button({ onAccount(drive.id) }, Modifier.padding(horizontal = 16.dp).testTag("drive-sign-in-again")) {
        Text(stringResource(R.string.drive_sign_in_again))
    }
}

fun needsSignIn(
    drive: ConnectionRecord,
    problem: Problem,
): Boolean =
    drive.state == ConnectionState.NEEDS_SIGN_IN || problem.code.startsWith("store.auth") ||
        problem.code.startsWith("connection.drive.account") || problem.code.startsWith("drive.client")
