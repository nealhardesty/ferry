package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.SideNames
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.sentence
import com.roadwaffle.ferry.words.waitingWords
import com.roadwaffle.ferry.words.words
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.PairPlan
import uniffi.ferry_ffi.PendingApproval
import uniffi.ferry_ffi.PlanItemRecord
import com.roadwaffle.ferry.ui.common.Row as ListRow

data class ReviewState(
    val pending: PendingApproval? = null,
    val pairs: List<Pair<PairPlan, List<PlanItemRecord>>>? = null,
    val problem: Problem? = null,
)

/** Why a run stopped to ask, and what it would do. */
class ReviewModel(
    private val core: CoreInterface,
    private val syncId: Long,
) : ViewModel() {
    private val mutableState = MutableStateFlow(ReviewState())
    val state: StateFlow<ReviewState> = mutableState.asStateFlow()

    init {
        viewModelScope.launch {
            try {
                val pending = core.pendingApprovalDetail(syncId)
                mutableState.update { it.copy(pending = pending) }
                val preview = core.previewSync(syncId)
                val pairs = preview.pairs().map { it to preview.items(it.pairId, 0u, SHOWN, changesOnly = true).items }
                mutableState.update { it.copy(pairs = pairs) }
            } catch (stopped: CancellationException) {
                throw stopped
            } catch (error: Exception) {
                mutableState.update { it.copy(problem = error.problem()) }
            }
        }
    }

    private companion object {
        const val SHOWN = 200u
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReviewScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val model = viewModel { ReviewModel(ferry.core, syncId) }
    val state by model.state.collectAsStateWithLifecycle()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val removed = stringResource(R.string.place_removed)
    val names = syncs.sync(syncId)?.let { ferry.syncs.names(it, removed) } ?: SideNames(removed, removed)
    val pending = state.pending
    Scaffold(
        topBar = {
            TopAppBar(title = { Text(stringResource(R.string.review_title)) }, navigationIcon = { BackButton(onBack) })
        },
        bottomBar = {
            if (pending != null) {
                Row(
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    OutlinedButton(onBack, Modifier.weight(1f)) { Text(stringResource(R.string.review_dont)) }
                    Button({
                        ferry.syncs.approve(syncId, pending.run.id)
                        onBack()
                    }, Modifier.weight(1f).testTag("approve")) { Text(stringResource(R.string.review_approve)) }
                }
            }
        },
    ) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("review"), contentPadding = readable()) {
            if (pending != null) {
                item { Note(stringResource(R.string.review_stopped)) }
                items(pending.guards) { asked ->
                    val other =
                        asked.locationId?.let {
                            places
                                .name(it, removed)
                        } ?: names.other
                    ListRow(
                        title = asked.guard.sentence(context, names.copy(other = other)),
                        icon = R.drawable.ic_warning,
                        // Why it stopped is what a person decides by: never cut.
                        lines = Int.MAX_VALUE,
                    )
                }
            }
            item { SectionTitle(R.string.review_changes) }
            state.problem?.let { item { ProblemRow(it) } }
            val pairs = state.pairs
            if (pairs == null &&
                state.problem == null
            ) {
                item { Waiting(Modifier.padding(24.dp), R.string.review_working) }
            }
            pairs?.forEach { (pair, changes) ->
                pair.waiting?.let { why ->
                    item { Note(stringResource(R.string.review_waiting, stringResource(waitingWords(why)))) }
                }
                if (changes.isEmpty() && pair.waiting == null) item { Note(stringResource(R.string.review_none)) }
                items(changes, key = { "${pair.pairId}/${it.path}/${it.action}/${it.side}" }) { change ->
                    val other =
                        places
                            .name(pair.locationId, removed)
                    ListRow(
                        title = change.path,
                        icon = R.drawable.ic_draft,
                        detail = change.action.words(context, change.side, names.copy(other = other)),
                    )
                }
                val more = pair.changes.toInt() - changes.size
                if (more > 0) item { Note(stringResource(R.string.review_more, more)) }
            }
        }
    }
}
