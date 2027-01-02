package com.roadwaffle.ferry.ui.places

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.FolderWay
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.words.bytes
import uniffi.ferry_ffi.LocationRecord

/** "Show to Other Apps" on a folder only Ferry sees, "Hide from Other Apps" on one that was shown; else nothing. */
@Composable
internal fun FolderWayRow(
    ferry: Ferry,
    location: LocationRecord,
) {
    val state by ferry.folderMoves.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var asks by remember { mutableStateOf<FolderWay?>(null) }
    if (state.moving == location.id) {
        Column(Modifier.testTag("folder-moving")) {
            Row(
                title = stringResource(R.string.move_now),
                icon = R.drawable.ic_folder,
                detail =
                    stringResource(
                        R.string.move_progress,
                        bytes(context, state.done.toULong()),
                        bytes(context, state.total.toULong()),
                    ),
            )
            val share = if (state.total > 0) state.done.toFloat() / state.total else 0f
            LinearProgressIndicator({ share }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp))
        }
        return
    }
    if (state.unfinished == location.id) {
        Row(
            title = stringResource(R.string.move_again),
            icon = R.drawable.ic_refresh,
            detail = stringResource(R.string.move_unfinished),
            modifier = Modifier.testTag("folder-move-again"),
            onClick = ferry.folderMoves::again,
        )
        ProblemDialog(state.problem, ferry.folderMoves::seen, ferry.folderMoves::again)
        return
    }
    state.arrived?.takeIf { it.first == location.id }?.let { (_, way) ->
        Note(stringResource(if (way == FolderWay.SHOW) R.string.move_shown else R.string.move_hidden))
    }
    ProblemDialog(state.problem.takeIf { state.failed == location.id }, ferry.folderMoves::seen)
    val way = ferry.folderMoves.way(location, places) ?: return
    val shows = way == FolderWay.SHOW
    Row(
        title = stringResource(if (shows) R.string.move_show else R.string.move_hide),
        icon = if (shows) R.drawable.ic_visibility else R.drawable.ic_visibility_off,
        detail = stringResource(if (shows) R.string.move_show_note else R.string.new_hidden_body),
        modifier = Modifier.testTag("folder-way"),
        onClick = { asks = way }.takeIf { state.moving == null && state.unfinished == null },
    )
    asks?.let { chosen ->
        ConfirmDialog(
            title = stringResource(if (shows) R.string.move_show_title else R.string.move_hide_title),
            body = stringResource(if (shows) R.string.move_show_body else R.string.move_hide_body),
            confirm = stringResource(if (shows) R.string.move_show_go else R.string.move_hide_go),
            onDismiss = { asks = null },
        ) { ferry.folderMoves.move(location, chosen) }
    }
}
