package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.SyncOverview

/** Whether Stop may not hold for this sync, which then can be turned off where it was stopped. */
@Composable
internal fun mayStartAgain(
    ferry: Ferry,
    sync: SyncOverview?,
): Boolean {
    val stopped by ferry.syncs.stopped.ids
        .collectAsStateWithLifecycle()
    return sync != null && ferry.syncs.stopped.mayStartAgain(sync, stopped)
}

/** Turns a sync off, as its menu does. */
@Composable
internal fun TurnOffButton(
    ferry: Ferry,
    sync: SyncOverview,
    modifier: Modifier = Modifier,
    onDone: () -> Unit = {},
) {
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }
    val words = stringResource(R.string.stopped_turn_off, sync.sync.settings.name)
    TextButton({
        scope.launch {
            runCatching { ferry.syncs.stopped.turnOff(sync.sync.id) }
                .onSuccess { onDone() }
                .onFailure { problem = it.problem() }
        }
    }, modifier.testTag("turn-off").semantics { contentDescription = words }) {
        Text(stringResource(R.string.sidebar_turn_off))
    }
    ProblemDialog(problem, { problem = null })
}

/** Under Stop, and under Sync Now after it: that the sync may start again by itself, and what keeps it from that. */
@Composable
internal fun TurnOffStopped(
    ferry: Ferry,
    sync: SyncOverview?,
) {
    if (sync == null || !mayStartAgain(ferry, sync)) return
    Column {
        Note(stringResource(R.string.stopped_again))
        TurnOffButton(ferry, sync, Modifier.fillMaxWidth().padding(horizontal = 16.dp))
    }
}
