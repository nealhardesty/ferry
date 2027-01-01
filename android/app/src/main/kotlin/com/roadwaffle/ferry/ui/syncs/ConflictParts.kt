package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SyncsState
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.wide.LocalPaneWidth
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.date
import com.roadwaffle.ferry.words.deletesForGood
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.time
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.ConflictVersion
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncSide

internal fun PlacesState.names(
    conflict: ConflictRecord,
    removed: String,
) = SideNames(name(conflict.hubLocationId, removed), name(conflict.targetLocationId, removed))

internal fun ConflictRecord.version(side: SyncSide): ConflictVersion = if (side == SyncSide.HUB) hub else target

internal fun ConflictRecord.location(side: SyncSide): Long =
    if (side == SyncSide.HUB) hubLocationId else targetLocationId

internal fun SyncsState.settings(syncId: Long): SyncDraft? = sync(syncId)?.sync?.settings

/** A vault of the sync is open without what it cannot read, and nothing can be decided meanwhile (SPEC §10.4). */
internal fun SyncsState.isSkipping(conflict: ConflictRecord): Boolean =
    sync(conflict.syncId)?.skippingUnreadable ?: conflict.skippingUnreadable

/**
 * Carries out an answer. Before a version goes that no trash will hold, it asks (SPEC §6.7). When the files have
 * changed meanwhile, the core does nothing, and that is said.
 */
@Composable
internal fun rememberDecide(
    ferry: Ferry,
    model: LoadModel<*>,
    syncs: SyncsState,
    onDone: () -> Unit = {},
): (ConflictRecord, ConflictChoice) -> Unit {
    var asking by remember { mutableStateOf<Pair<ConflictRecord, ConflictChoice>?>(null) }
    var changed by remember { mutableStateOf(false) }
    val decide = { conflict: ConflictRecord, choice: ConflictChoice ->
        model.act { if (ferry.core.resolveConflict(conflict.id, choice)) onDone() else changed = true }
    }
    asking?.let { (conflict, choice) ->
        ConfirmDialog(
            title = stringResource(R.string.conflict_delete_title, lastName(conflict.path)),
            body = stringResource(R.string.conflict_delete_body),
            confirm = stringResource(R.string.conflict_delete),
            destructive = true,
            onDismiss = { asking = null },
        ) { decide(conflict, choice) }
    }
    ProblemDialog(
        Problem(
            R.string.conflict_changed,
            R.string.conflict_changed_advice,
            "sync.conflict_changed",
        ).takeIf { changed },
        { changed = false },
    )
    return { conflict, choice ->
        if (conflict.deletesForGood(choice, syncs.settings(conflict.syncId))) {
            asking = conflict to choice
        } else {
            decide(conflict, choice)
        }
    }
}

/** Whether what is this wide with letters of the usual size fits beside itself. Larger letters need more room. */
@Composable
internal fun hasRoomFor(width: Dp): Boolean = LocalPaneWidth.current / LocalDensity.current.fontScale >= width

/** Both versions, side by side where there is room for two. */
@Composable
internal fun TwoVersions(version: @Composable (SyncSide, Modifier) -> Unit) {
    val space = Arrangement.spacedBy(12.dp)
    val outside = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)
    if (hasRoomFor(SIDE_BY_SIDE)) {
        Row(outside.height(IntrinsicSize.Min), space) {
            SyncSide.entries.forEach { version(it, Modifier.weight(1f).fillMaxHeight()) }
        }
    } else {
        Column(outside, space) { SyncSide.entries.forEach { version(it, Modifier.fillMaxWidth()) } }
    }
}

private val SIDE_BY_SIDE = 340.dp

/** One folder's version: where it is, which is newer, how large it is and when it changed. */
@Composable
internal fun VersionTile(
    conflict: ConflictRecord,
    side: SyncSide,
    place: String,
    isNewer: Boolean,
    modifier: Modifier,
    /** What is in it, above the facts. */
    look: (@Composable () -> Unit)? = null,
    actions: @Composable () -> Unit,
) = Surface(
    modifier.testTag("version-${side.name.lowercase()}"),
    shape = RoundedCornerShape(12.dp),
    color = MaterialTheme.colorScheme.surfaceContainer,
) {
    Column(Modifier.padding(12.dp), Arrangement.spacedBy(6.dp)) {
        Text(place, style = MaterialTheme.typography.titleSmall)
        if (isNewer) {
            Surface(shape = RoundedCornerShape(50), color = MaterialTheme.colorScheme.secondaryContainer) {
                Text(
                    stringResource(R.string.conflict_newer),
                    Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                    style = MaterialTheme.typography.labelSmall,
                )
            }
        }
        look?.invoke()
        Facts(conflict.version(side), conflict.isFolder)
        actions()
    }
}

@Composable
private fun Facts(
    version: ConflictVersion,
    isFolder: Boolean,
) {
    val context = LocalContext.current
    val size = version.size
    val colors = MaterialTheme.colorScheme
    Column(Modifier.semantics(mergeDescendants = true) {}) {
        val modified = version.modifiedMs.takeIf { size != null }
        val words =
            when {
                size == null && isFolder -> stringResource(R.string.conflict_folder)
                size == null -> stringResource(R.string.conflict_no_file)
                size == 0uL -> stringResource(R.string.conflict_empty)
                else -> bytes(context, size)
            }
        Text(
            words,
            color = if (size == 0uL) colors.error else colors.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        if (modified != null) {
            val at = "${date(context, modified)}, ${time(context, modified)}"
            Text(
                stringResource(R.string.conflict_when, at) + "\n" + ago(context, modified),
                color = colors.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

/** What a choice is called, by the folder whose version stays. */
@Composable
internal fun ConflictChoice.words(names: SideNames): String =
    when (this) {
        ConflictChoice.KEEP_HUB -> stringResource(R.string.conflict_keep, names.first)
        ConflictChoice.KEEP_TARGET -> stringResource(R.string.conflict_keep, names.other)
        ConflictChoice.KEEP_BOTH -> stringResource(R.string.conflict_both)
    }
