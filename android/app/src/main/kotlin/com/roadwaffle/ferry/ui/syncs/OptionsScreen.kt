package com.roadwaffle.ferry.ui.syncs

import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.oneLine
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConflictRule
import uniffi.ferry_ffi.SyncConditions
import uniffi.ferry_ffi.SyncDraft
import uniffi.ferry_ffi.SyncMode

/** What a sync follows when it has no conditions of its own: Wi-Fi only (SPEC §5.4). */
val usualConditions =
    SyncConditions(wifiOnly = true, emptyList(), charging = false, tailscale = false, notLowPower = false)

private enum class Asks { NAME, MODE, BOTH_CHANGED, TRASH, FILTER, LARGEST, GUARD }

/** How a sync goes about it. Everything has a value already; nobody has to come here. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OptionsScreen(
    ferry: Ferry,
    syncId: Long,
    onBack: () -> Unit,
) {
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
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

    fun conditions(edit: (SyncConditions) -> SyncConditions) =
        change { it.copy(conditions = edit(it.conditions ?: usualConditions)) }
    if (networks && settings != null) {
        WifiNamesScreen(
            ferry,
            settings.conditions?.wifiNames.orEmpty(),
            // A named network is a Wi-Fi network: the one switch follows the other.
            { names -> conditions { it.copy(wifiNames = names, wifiOnly = it.wifiOnly || names.isNotEmpty()) } },
        ) { networks = false }
        return
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.options)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        if (settings == null) return@Scaffold
        val conditions = settings.conditions ?: usualConditions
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
            SectionTitle(R.string.option_only)
            Toggle(
                R.string.option_own,
                R.string.option_own_note,
                R.drawable.ic_settings,
                settings.conditions != null,
            ) { on ->
                change { it.copy(conditions = if (on) usualConditions else null) }
            }
            if (settings.conditions != null) {
                Conditions(conditions, ::conditions) { networks = true }
            }
            SectionTitle(R.string.option_files)
            Row(
                title = stringResource(R.string.option_both),
                icon = R.drawable.ic_swap_horiz,
                detail = stringResource(settings.conflictRule.words()),
                onClick = { asks = Asks.BOTH_CHANGED },
            )
            Row(
                title = stringResource(R.string.trash_title),
                icon = R.drawable.ic_delete,
                detail =
                    if (settings.useTrash) {
                        val days = settings.trashDays.toInt()
                        pluralStringResource(R.plurals.option_trash_days, days, days)
                    } else {
                        stringResource(R.string.option_trash_off)
                    },
                onClick = { asks = Asks.TRASH },
            )
            Row(
                title = stringResource(R.string.option_filter),
                icon = R.drawable.ic_visibility_off,
                detail =
                    settings.filterText
                        .lines()
                        .filter { it.isNotBlank() }
                        .joinToString(", ")
                        .ifEmpty { stringResource(R.string.option_filter_none) },
                onClick = { asks = Asks.FILTER },
            )
            Row(
                title = stringResource(R.string.option_largest),
                icon = R.drawable.ic_draft,
                detail = largest(context, settings.maxFileSize),
                onClick = { asks = Asks.LARGEST },
            )
            Toggle(R.string.option_git, R.string.option_git_note, R.drawable.ic_fork_right, settings.includeGit) { on ->
                change { it.copy(includeGit = on) }
            }
            SectionTitle(R.string.option_safety)
            Row(
                title = stringResource(R.string.option_guard),
                icon = R.drawable.ic_warning,
                detail = stringResource(R.string.option_guard_at, settings.guardPercent.toInt()),
                onClick = { asks = Asks.GUARD },
            )
            Toggle(
                R.string.option_review,
                R.string.option_review_note,
                R.drawable.ic_list,
                settings.reviewFirstRun,
            ) { on -> change { it.copy(reviewFirstRun = on) } }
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

        Asks.LARGEST -> {
            OneOf(
                R.string.option_largest,
                // As lists of one: no limit is an answer too.
                (listOf(null) + SIZES).map { listOf(it) to largest(context, it) },
                listOf(settings?.maxFileSize),
                close,
            ) { (size) -> change { it.copy(maxFileSize = size) } }
        }

        Asks.GUARD -> {
            OneOf(
                R.string.option_guard,
                SHARES.map { it to stringResource(R.string.option_guard_at, it) },
                settings?.guardPercent?.toInt(),
                close,
            ) { share -> change { it.copy(guardPercent = share.toUByte()) } }
        }

        Asks.BOTH_CHANGED -> {
            OneOf(
                R.string.option_both,
                ConflictRule.entries.map {
                    it to stringResource(it.words())
                },
                settings?.conflictRule,
                close,
            ) { rule ->
                change { it.copy(conflictRule = rule) }
            }
        }

        Asks.TRASH -> {
            val choices =
                trashDays.map { it to pluralStringResource(R.plurals.option_trash_days, it.toInt(), it.toInt()) } +
                    (0u to stringResource(R.string.option_trash_off))
            val now = settings?.let { if (it.useTrash) it.trashDays else 0u }
            OneOf(R.string.trash_title, choices, now, close) { days ->
                change { if (days == 0u) it.copy(useTrash = false) else it.copy(useTrash = true, trashDays = days) }
            }
        }

        Asks.FILTER -> {
            FilterDialog(settings?.filterText.orEmpty(), close) { text -> change { it.copy(filterText = text) } }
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

/** A sync's own conditions. They hold for a start by itself; Sync Now needs only a network. */
@Composable
private fun Conditions(
    now: SyncConditions,
    onChange: ((SyncConditions) -> SyncConditions) -> Unit,
    onNetworks: () -> Unit,
) {
    if (now.wifiNames.isEmpty()) {
        Toggle(R.string.option_wifi, R.string.option_wifi_note, R.drawable.ic_wifi, now.wifiOnly) { on ->
            onChange { it.copy(wifiOnly = on) }
        }
    }
    Row(
        title = stringResource(R.string.option_networks),
        icon = R.drawable.ic_wifi,
        detail = now.wifiNames.joinToString(", ").ifEmpty { stringResource(R.string.option_networks_any) },
        onClick = onNetworks,
    )
    Toggle(
        R.string.option_charging,
        R.string.option_charging_note,
        R.drawable.ic_battery_charging_full,
        now.charging,
    ) { on -> onChange { it.copy(charging = on) } }
    Toggle(R.string.option_tailscale, R.string.option_tailscale_note, R.drawable.ic_dns, now.tailscale) { on ->
        onChange { it.copy(tailscale = on) }
    }
    Toggle(
        R.string.option_saver,
        R.string.option_saver_note,
        R.drawable.ic_battery_charging_full,
        now.notLowPower,
    ) { on ->
        onChange { it.copy(notLowPower = on) }
    }
}

private fun largest(
    context: Context,
    size: ULong?,
) = if (size == null) {
    context.getString(R.string.option_largest_none)
} else {
    context.getString(R.string.option_largest_at, bytes(context, size))
}

private val SIZES = listOf(10uL, 50uL, 100uL, 500uL, 1000uL, 4000uL).map { it * 1_000_000uL }
private val SHARES = listOf(5, 10, 25, 50, 75, 100)

@StringRes
private fun ConflictRule.words(): Int =
    when (this) {
        ConflictRule.KEEP_BOTH -> R.string.rule_both
        ConflictRule.NEWEST_WINS -> R.string.rule_newest
        ConflictRule.HUB_WINS -> R.string.rule_first
        ConflictRule.TARGET_WINS -> R.string.rule_other
    }

private val trashDays = listOf(7u, 30u, 90u, 365u)

@Composable
internal fun Toggle(
    @StringRes title: Int,
    @StringRes detail: Int,
    icon: Int,
    on: Boolean,
    onChange: (Boolean) -> Unit,
) = Row(
    title = stringResource(title),
    icon = icon,
    detail = stringResource(detail),
    modifier = Modifier.switched(on),
    onClick = { onChange(!on) },
    trailing = { Switch(on, onCheckedChange = null) },
)

/** A question with one answer of several, which is chosen with one tap. */
@Composable
internal fun <T> OneOf(
    @StringRes title: Int,
    choices: List<Pair<T, String>>,
    current: T?,
    onDismiss: () -> Unit,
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
        }
    },
)

@Composable
private fun FilterDialog(
    current: String,
    onDismiss: () -> Unit,
    onSave: (String) -> Unit,
) {
    var text by rememberSaveable { mutableStateOf(current) }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                onSave(text.trim())
            }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.option_filter)) },
        text = {
            Column {
                OutlinedTextField(
                    text,
                    { text = it },
                    Modifier.fillMaxWidth().testTag("filter"),
                    placeholder = { Text("*.tmp") },
                    minLines = 3,
                    keyboardOptions =
                        KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                )
                Note(stringResource(R.string.option_filter_note))
            }
        },
    )
}
