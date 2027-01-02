package com.roadwaffle.ferry.ui.syncs

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.oneLine
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncMode

private enum class Asks { NAME, MODE }

/** How a sync goes about it. Everything has a value already; nobody has to come here. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OptionsScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var asks by rememberSaveable { mutableStateOf<Asks?>(null) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    val settings = syncs.sync(syncId)?.sync?.settings
    val scroll = rememberScrollState()
    var networks by rememberSaveable { mutableStateOf(false) }
    var mode by remember { mutableStateOf<SyncMode?>(null) }

    fun change(edit: (SyncDraft) -> SyncDraft) {
        scope.launch {
            try {
                // From what the core has now, not from what was on the screen.
                ferry.core.updateSync(
                    syncId,
                    edit(
                        ferry.core
                            .sync(syncId)
                            .sync.settings,
                    ),
                )
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.problem()
            }
        }
    }

    if (networks && settings != null) {
        WifiNamesScreen(
            ferry,
            settings.conditions?.wifiNames.orEmpty(),
            { names -> change { it.onNetworks(names) } },
        ) { networks = false }
        return
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.options)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        if (settings == null) return@Scaffold
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(scroll)
                .padding(readable())
                .testTag("options"),
        ) {
            Row(
                title = stringResource(R.string.form_name),
                icon = R.drawable.ic_edit,
                detail = settings.name,
                onClick = { asks = Asks.NAME },
            )
            Row(
                title = stringResource(settings.mode.title()),
                icon = settings.mode.icon(),
                detail = stringResource(settings.mode.oneLine()),
                onClick = { asks = Asks.MODE },
            )
            OptionRows(settings, isNew = false, onNetworks = { networks = true }, ::change)
        }
    }
    val close = { asks = null }
    when (asks) {
        Asks.NAME -> {
            NameDialog(
                stringResource(R.string.option_rename),
                stringResource(R.string.save),
                settings?.name.orEmpty(),
                close,
            ) { name -> change { it.copy(name = name) } }
        }

        Asks.MODE -> {
            OneOf(
                R.string.new_how,
                SyncMode.entries.map { it to stringResource(it.title()) },
                settings?.mode,
                close,
            ) { chosen -> if (chosen != settings?.mode) mode = chosen }
        }

        null -> {}
    }
    mode?.let { chosen ->
        ConfirmDialog(
            title = stringResource(chosen.title()),
            body = stringResource(chosen.oneLine()) + "\n\n" + stringResource(R.string.option_mode_body),
            confirm = stringResource(R.string.new_change),
            onDismiss = { mode = null },
        ) { change { it.copy(mode = chosen) } }
    }
    ProblemDialog(problem, { problem = null })
}

/** A question with one answer of several, which is chosen with one tap. */
@Composable
internal fun <T> OneOf(
    @StringRes title: Int,
    choices: List<Pair<T, String>>,
    current: T?,
    onDismiss: () -> Unit,
    /** Where another value than these can be typed. */
    onOther: (() -> Unit)? = null,
    onChoose: (T) -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    confirmButton = {},
    dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    title = { Text(stringResource(title)) },
    text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            choices.forEach { (value, words) ->
                ListItem(
                    modifier =
                        Modifier.fillMaxWidth().selectable(value == current, role = Role.RadioButton) {
                            onDismiss()
                            onChoose(value)
                        },
                    leadingContent = { RadioButton(value == current, onClick = null) },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                ) { Text(words) }
            }
            if (onOther != null) {
                TextButton({
                    onDismiss()
                    onOther()
                }) { Text(stringResource(R.string.limit_other)) }
            }
        }
    },
)
