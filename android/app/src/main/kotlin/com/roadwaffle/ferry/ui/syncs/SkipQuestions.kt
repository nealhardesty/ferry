package com.roadwaffle.ferry.ui.syncs

import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CopiesOutcome
import com.roadwaffle.ferry.runtime.CopiesRequest
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.SkipNotice
import com.roadwaffle.ferry.runtime.SkipRequest
import com.roadwaffle.ferry.runtime.Skips
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.words.bytes
import kotlinx.coroutines.delay
import androidx.compose.foundation.layout.Row as Across

/** What Don't Sync This asks, wherever it was chosen: the menu it was in is gone by then. */
@Composable
internal fun SkipQuestions(ferry: Ferry) {
    val state by ferry.skips.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    state.request?.let { Which(it, places, ferry.skips) }
    state.copies?.let { Copies(it, places, ferry.skips) }
    state.still?.let { still ->
        AlertDialog(
            onDismissRequest = ferry.skips::stillSeen,
            confirmButton = { TextButton(ferry.skips::stillSeen) { Text(stringResource(R.string.ok)) } },
            title = { Text(stringResource(R.string.still_title, still.name)) },
            text = { Text(stringResource(R.string.still_body, still.above)) },
        )
    }
    ProblemDialog(state.problem, ferry.skips::problemSeen)
}

@Composable
private fun SheetTitle(text: String) =
    Text(
        text,
        Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { heading() },
        style = MaterialTheme.typography.titleLarge,
    )

/** Which of several syncs, or whether Ferry's own list will do where no file can be written. */
@Composable
private fun Which(
    request: SkipRequest,
    places: PlacesState,
    skips: Skips,
) = Sheet(skips::closeRequest) {
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp).testTag("skip-which")) {
        val several = request.why == SkipRequest.Why.SEVERAL_SYNCS
        SheetTitle(stringResource(R.string.folder_dont_sync))
        if (several) {
            Note(stringResource(R.string.skip_several, request.item.name))
            Row(
                title = stringResource(R.string.skip_everywhere),
                icon = R.drawable.ic_visibility_off,
                detail = stringResource(R.string.skip_everywhere_note),
                onClick = { skips.everywhere(request) },
            )
            for (sync in request.whole) {
                Note(
                    stringResource(R.string.skip_whole, sync.sync.settings.name),
                    color = MaterialTheme.colorScheme.tertiary,
                )
            }
        } else {
            val place = places.name(request.item.locationId)
            Note(stringResource(R.string.skip_read_only, place, request.item.name))
        }
        for (carried in request.item.carried) {
            val name = carried.sync.sync.settings.name
            Row(
                title = stringResource(if (several) R.string.skip_only else R.string.skip_in, name),
                icon = R.drawable.ic_sync,
                onClick = { skips.only(request, carried) },
            )
        }
        if (several && request.item.carried.isNotEmpty()) Note(stringResource(R.string.skip_only_note))
    }
}

/** What becomes of the copies: how many, how large, where, and that they do not go to trash. */
@Composable
private fun Copies(
    request: CopiesRequest,
    places: PlacesState,
    skips: Skips,
) = Sheet(skips::closeCopies) {
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp).testTag("skip-copies")) {
        val item = request.item
        SheetTitle(
            if (request.leavesOut) {
                stringResource(R.string.folder_dont_sync)
            } else {
                stringResource(R.string.copies_of, item.name)
            },
        )
        val outcome = request.outcome
        if (outcome != null) {
            Outcome(outcome)
            TextButton(skips::closeCopies, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.done)) }
            return@Column
        }
        if (request.leavesOut) Note(item.path, color = MaterialTheme.colorScheme.onSurface)
        if (request.leavesOut && request.among.size > 1) InWhich(request, skips)
        for (carried in item.carried) {
            val settings = carried.sync.sync.settings
            val first = places.name(settings.hubLocationId)
            Note(
                if (request.leavesOut) {
                    stringResource(R.string.skip_stops, settings.name, first)
                } else {
                    stringResource(R.string.copies_first, first, settings.name)
                },
            )
        }
        if (request.leavesOut) {
            Row(
                title = stringResource(R.string.skip_keep),
                icon = R.drawable.ic_check,
                detail = stringResource(R.string.skip_keep_note),
                onClick = { skips.keepCopies() }.takeIf { !request.working },
            )
        }
        if (item.carried.any { it.sync.skippingUnreadable }) {
            Note(stringResource(R.string.copies_skipping), color = MaterialTheme.colorScheme.error)
            return@Column
        }
        Remove(request, places, skips)
    }
}

/** One sync, or every one that has the file. */
@Composable
private fun InWhich(
    request: CopiesRequest,
    skips: Skips,
) = Column(Modifier.selectableGroup().testTag("skip-in")) {
    Note(stringResource(R.string.skip_in_which))
    val all = request.item.carried.size == request.among.size
    RadioChoice(stringResource(R.string.skip_in_all), all) { skips.choose(null) }
    for (carried in request.among) {
        RadioChoice(carried.sync.sync.settings.name, !all && carried in request.item.carried) { skips.choose(carried) }
    }
}

@Composable
private fun Remove(
    request: CopiesRequest,
    places: PlacesState,
    skips: Skips,
) {
    val context = LocalContext.current
    val size = request.bytes?.takeIf { it > 0u }?.let { bytes(context, it) }
    val files = request.files
    val where =
        request.item.carried
            .flatMap { one -> one.sync.targets.filter { one.pairId == null || it.pairId == one.pairId } }
            .distinctBy { it.locationId }
            .joinToString(", ") { places.name(it.locationId) }
    val count =
        when {
            request.working -> stringResource(R.string.copies_removing)
            request.counting -> stringResource(R.string.copies_counting)
            files == null -> stringResource(R.string.copies_unknown)
            else -> pluralStringResource(R.plurals.files, files.toInt(), files.toInt())
        }
    Row(
        title =
            if (size == null) {
                stringResource(R.string.copies_remove)
            } else {
                stringResource(R.string.copies_remove_free, size)
            },
        icon = R.drawable.ic_delete,
        tint = MaterialTheme.colorScheme.error,
        detail = stringResource(R.string.copies_in, where, count) + "\n" + stringResource(R.string.copies_how),
        modifier = Modifier.testTag("remove-copies"),
        // What is asked is asked with its number: not before it is known, or known not to be.
        onClick = { skips.removeCopies() }.takeIf { !request.working && !request.counting },
    )
}

@Composable
private fun Outcome(outcome: CopiesOutcome) {
    Row(removedWords(outcome), R.drawable.ic_check_circle, tint = MaterialTheme.colorScheme.primary, lines = 4)
    outcome.kept.take(KEPT_SHOWN).forEach { Note(stringResource(R.string.copies_kept, it)) }
    val more = outcome.kept.size - KEPT_SHOWN
    if (more > 0) Note(stringResource(R.string.review_more, more))
}

@Composable
private fun removedWords(outcome: CopiesOutcome): String {
    if (outcome.removed == 0uL) return stringResource(R.string.copies_none)
    val count = outcome.removed.toInt()
    return pluralStringResource(R.plurals.copies_removed, count, count, bytes(LocalContext.current, outcome.freed))
}

/** What Don't Sync This did, at the foot of the screen, with Undo and Remove Copies while it is there. */
@Composable
internal fun SkipBanner(
    ferry: Ferry,
    modifier: Modifier = Modifier,
) {
    val state by ferry.skips.state.collectAsStateWithLifecycle()
    val notice = state.notice
    val waits = LocalAccessibilityManager.current
    LaunchedEffect(notice) {
        if (notice == null) return@LaunchedEffect
        // Longer for somebody who listens to the screen, as Android asks.
        val longer = waits?.calculateRecommendedTimeoutMillis(SHOWN_MS, containsText = true, containsControls = true)
        delay(longer ?: SHOWN_MS)
        ferry.skips.closeNotice(notice)
    }
    AnimatedContent(notice, modifier, label = "not synced") { said ->
        if (said == null) return@AnimatedContent
        Surface(
            Modifier
                .padding(horizontal = 12.dp)
                .widthIn(max = 560.dp)
                .testTag("skip-notice")
                .semantics { liveRegion = LiveRegionMode.Polite },
            shape = RoundedCornerShape(12.dp),
            color = MaterialTheme.colorScheme.inverseSurface,
            shadowElevation = 6.dp,
        ) {
            Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 4.dp)) {
                Text(
                    when (said) {
                        is SkipNotice.Left -> stringResource(R.string.skip_done, said.item.name)
                        is SkipNotice.Back -> stringResource(R.string.skip_back, said.name)
                        is SkipNotice.Removed -> removedWords(said.outcome) + keptWords(said.outcome)
                    },
                    Modifier.padding(end = 8.dp, bottom = 8.dp),
                )
                if (said is SkipNotice.Left) {
                    val tint = MaterialTheme.colorScheme.inversePrimary
                    Across(Modifier.fillMaxWidth(), Arrangement.End) {
                        TextButton({ ferry.skips.ask(said.item, leavesOut = false) }) {
                            Text(stringResource(R.string.skip_remove_copies), color = tint)
                        }
                        if (said.canUndo) {
                            TextButton({ ferry.skips.undo(said.item) }) {
                                Text(stringResource(R.string.skip_undo), color = tint)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun keptWords(outcome: CopiesOutcome): String {
    val kept = outcome.kept.size
    return if (kept == 0) "" else " " + pluralStringResource(R.plurals.copies_kept_more, kept, kept)
}

private const val KEPT_SHOWN = 20
private const val SHOWN_MS = 10_000L
