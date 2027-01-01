package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Heading
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.failure
import com.roadwaffle.ferry.words.lastName
import com.roadwaffle.ferry.words.parentPath
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SyncIssue
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncSide

/** What one sync cannot copy. */
internal data class SyncProblems(
    val sync: SyncOverview,
    val issues: List<SyncIssue>,
    /** There are more than were read. */
    val more: Boolean,
) {
    /** Where the file is, when the issue is about one side. */
    fun location(issue: SyncIssue): Long? =
        when (issue.side) {
            SyncSide.HUB -> sync.sync.settings.hubLocationId
            SyncSide.TARGET -> sync.targets.firstOrNull { it.pairId == issue.pairId }?.locationId
            null -> null
        }

    companion object {
        /** Of one sync, or of every sync that has any. */
        suspend fun read(
            core: CoreInterface,
            syncId: Long?,
        ): List<SyncProblems> {
            val syncs = if (syncId != null) listOf(core.sync(syncId)) else core.syncs().filter { it.issues > 0u }
            return syncs
                .map {
                    val page = core.syncIssues(it.sync.id, null, SHOWN.toUInt())
                    SyncProblems(it, page.issues, page.next != null)
                }.filter { it.issues.isNotEmpty() }
        }
    }
}

/** The files a sync, or any sync, cannot copy, each with why and what to do (SPEC §6.5). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProblemsScreen(
    ferry: Ferry,
    /** `null`: those of every sync. */
    syncId: Long?,
    onBack: () -> Unit,
    onFolder: (Long, String) -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                SyncProblems.read(ferry.core, syncId)
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val removed = stringResource(R.string.place_removed)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.sync_problems)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val groups = state.value
        if (groups == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (groups.isEmpty()) {
            EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.problems_none),
                stringResource(R.string.problems_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("problems"), contentPadding = readable()) {
                item { Note(stringResource(R.string.problems_note)) }
                groups.forEach { group ->
                    if (syncId == null) item { Heading(group.sync.sync.settings.name) }
                    items(group.issues, key = { it.id }) { issue ->
                        val location = group.location(issue)
                        IssueRow(issue, location?.let { places.name(it, removed) }) {
                            if (location != null) onFolder(location, parentPath(issue.path))
                        }
                    }
                    if (group.more) item { Note(stringResource(R.string.problems_more, SHOWN)) }
                }
            }
        }
    }
}

@Composable
private fun IssueRow(
    issue: SyncIssue,
    /** Where the file is; `null` when the issue names no side. */
    place: String?,
    onFolder: () -> Unit,
) = Column {
    val (what, next) = issueWords(issue.code)
    val seen = ago(LocalContext.current, issue.firstSeenMs)
    Row(
        title = issue.path,
        icon = R.drawable.ic_error,
        tint = MaterialTheme.colorScheme.error,
        detail =
            "${stringResource(what)} ${stringResource(next)}\n" +
                if (place == null) {
                    stringResource(R.string.problems_seen, seen, issue.code)
                } else {
                    stringResource(R.string.problems_in, place, seen, issue.code)
                },
    )
    if (place != null) {
        val spoken = stringResource(R.string.problems_folder_of, lastName(issue.path))
        TextButton(
            onFolder,
            // Under the words, beside the symbol.
            Modifier.padding(start = 44.dp).semantics { contentDescription = spoken },
        ) { Text(stringResource(R.string.problems_folder)) }
    }
}

/** What is wrong with a file, and what to do about it, from the core's code. */
fun issueWords(code: String): Pair<Int, Int> =
    when (code) {
        "name_not_allowed" -> R.string.issue_name to R.string.issue_name_next
        "too_long" -> R.string.issue_long to R.string.issue_long_next
        "case_clash" -> R.string.issue_case to R.string.issue_case_next
        "link" -> R.string.issue_link to R.string.issue_link_next
        "read_only" -> R.string.issue_read_only to R.string.issue_read_only_next
        "ignore_unreadable" -> R.string.issue_ignore to R.string.issue_ignore_next
        else -> failure(code).let { it.headline to it.advice }
    }

private const val SHOWN = 500
