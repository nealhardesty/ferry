package com.roadwaffle.ferry.ui.wide

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LiveRun
import com.roadwaffle.ferry.ui.common.Sheet
import com.roadwaffle.ferry.ui.syncs.RunBar
import com.roadwaffle.ferry.ui.syncs.TurnOffStopped
import com.roadwaffle.ferry.ui.syncs.mayStartAgain
import com.roadwaffle.ferry.ui.common.Row as ListRow

/** Syncing Now: each run with how far it has got and its Stop (SPEC §16.1). It stays when the last one ends. */
@Composable
internal fun RunningSyncs(
    ferry: Ferry,
    onDismiss: () -> Unit,
    onSyncs: () -> Unit,
) = Sheet(onDismiss) {
    val state by ferry.syncs.state.collectAsStateWithLifecycle()
    Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().testTag("syncing-now")) {
        Text(
            stringResource(R.string.syncing_now),
            Modifier.padding(horizontal = 16.dp).semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
        )
        if (state.live.isEmpty()) ListRow(stringResource(R.string.syncing_none), R.drawable.ic_check_circle)
        // In the order of the list of syncs, so that none moves under the finger.
        state.syncs.forEach { sync ->
            val run = state.live[sync.sync.id]
            val name = sync.sync.settings.name
            if (run != null) {
                Running(name, run) { ferry.syncs.stop(sync.sync.id) }
            } else if (mayStartAgain(ferry, sync)) {
                ListRow(name, R.drawable.ic_stop, detail = stringResource(R.string.status_stopped))
            }
            TurnOffStopped(ferry, sync)
        }
        ListRow(stringResource(R.string.syncing_all), R.drawable.ic_sync, onClick = {
            onDismiss()
            onSyncs()
        })
    }
}

@Composable
private fun Running(
    name: String,
    run: LiveRun,
    onStop: () -> Unit,
) = Row(
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
    Arrangement.spacedBy(16.dp),
    Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(6.dp)) {
        Text(name, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
        RunBar(run)
        Text(
            if (run.total > 0u) {
                stringResource(R.string.sync_progress, run.done.toLong(), run.total.toLong())
            } else {
                stringResource(R.string.sync_comparing)
            },
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
    val words = stringResource(R.string.syncing_stop, name)
    OutlinedButton(onStop, Modifier.semantics { contentDescription = words }) { Text(stringResource(R.string.stop)) }
}
