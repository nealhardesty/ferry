package com.roadwaffle.ferry.ui.settings

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.browse.words
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.buildInfo

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(ferry: Ferry) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var removing by remember { mutableStateOf<ConnectionRecord?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    Scaffold(topBar = { TopAppBar(title = { Text(stringResource(R.string.nav_settings)) }) }) { padding ->
        LazyColumn(Modifier.padding(padding)) {
            item {
                SectionTitle(R.string.settings_locations)
                Row(
                    title = stringResource(R.string.settings_access),
                    icon = R.drawable.ic_smartphone,
                    detail =
                        stringResource(
                            if (places.storageAllowed) R.string.settings_access_on else R.string.settings_access_off,
                        ),
                    onClick = context::openFilesAccess,
                )
                SectionTitle(R.string.settings_connections)
                if (places.connections.isEmpty()) Note(stringResource(R.string.settings_none))
            }
            items(places.connections.values.sortedBy { it.name.lowercase() }, key = { it.id }) { connection ->
                Row(
                    title = connection.name,
                    icon = R.drawable.ic_dns,
                    detail = connection.kind.words(),
                    trailing = {
                        SymbolButton(R.drawable.ic_delete, R.string.remove) { removing = connection }
                    },
                )
            }
            item {
                SectionTitle(R.string.settings_about)
                Row(
                    title = stringResource(R.string.settings_version),
                    icon = R.drawable.ic_info,
                    detail = buildInfo().version,
                )
            }
        }
    }
    removing?.let { connection ->
        ConfirmDialog(
            title = stringResource(R.string.connection_remove_title, connection.name),
            body = stringResource(R.string.connection_remove_body),
            confirm = stringResource(R.string.remove),
            destructive = true,
            onDismiss = { removing = null },
        ) {
            scope.launch {
                runCatching { ferry.core.removeConnection(connection.id) }.onFailure { problem = it.problem() }
                ferry.places.reload()
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}
