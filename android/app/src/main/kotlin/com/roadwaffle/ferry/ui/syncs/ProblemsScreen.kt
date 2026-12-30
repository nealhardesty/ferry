package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.LoadModel
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.failure
import uniffi.ferry_ffi.Event

/** The files a sync cannot copy, each with why and what to do (SPEC §6.5). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProblemsScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val model =
        viewModel {
            LoadModel(ferry.events, { it is Event.SyncsChanged || it is Event.SyncRunFinished }) {
                ferry.core.syncIssues(syncId, null, SHOWN).issues
            }
        }
    val state by model.state.collectAsStateWithLifecycle()
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.sync_problems)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val issues = state.value
        if (issues == null) {
            state.problem?.let { ProblemRow(it, Modifier.padding(padding)) } ?: Waiting(Modifier.padding(padding))
        } else if (issues.isEmpty()) {
            EmptyState(
                R.drawable.ic_check,
                stringResource(R.string.problems_none),
                stringResource(R.string.problems_none_body),
                Modifier.padding(padding),
            )
        } else {
            LazyColumn(Modifier.padding(padding).testTag("problems"), contentPadding = readable()) {
                item { Note(stringResource(R.string.problems_note)) }
                items(issues, key = { it.id }) { issue ->
                    val (what, next) = issueWords(issue.code)
                    Row(
                        title = issue.path,
                        icon = R.drawable.ic_error,
                        tint = MaterialTheme.colorScheme.error,
                        detail =
                            "${stringResource(what)} ${stringResource(next)}\n" +
                                stringResource(R.string.details, issue.code),
                    )
                }
            }
        }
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

private const val SHOWN = 500u
