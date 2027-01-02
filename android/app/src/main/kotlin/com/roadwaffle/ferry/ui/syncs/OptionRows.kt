package com.roadwaffle.ferry.ui.syncs

import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardCapitalization
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.NumberDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.title
import uniffi.ferry_ffi.ConflictRule
import uniffi.ferry_ffi.SyncConditions
import uniffi.ferry_ffi.SyncDraft

/** What a sync follows when it has no conditions of its own: Wi-Fi only (SPEC §5.4). */
val usualConditions =
    SyncConditions(wifiOnly = true, emptyList(), charging = false, tailscale = false, notLowPower = false)

/** A sync that starts on these networks only. A named one is a Wi-Fi network: the one switch follows the other. */
internal fun SyncDraft.onNetworks(names: List<String>): SyncDraft {
    val now = conditions ?: usualConditions
    return copy(conditions = now.copy(wifiNames = names, wifiOnly = now.wifiOnly || names.isNotEmpty()))
}

private enum class Chooses { BOTH_CHANGED, TRASH, FILTER, LARGEST, GUARD }

/** Which of the limits is typed, when none of those offered fits. */
private enum class Types { TRASH, LARGEST, GUARD }

/**
 * Everything a sync can be told beside its folders, its direction and when it runs: the same rows before its first run
 * as after. Each has a value already.
 */
@Composable
internal fun OptionRows(
    settings: SyncDraft,
    /** A new sync asks about its first run where it says what one does. */
    isNew: Boolean,
    onNetworks: () -> Unit,
    change: ((SyncDraft) -> SyncDraft) -> Unit,
) = Column {
    val context = LocalContext.current
    var asks by rememberSaveable { mutableStateOf<Chooses?>(null) }
    var types by rememberSaveable { mutableStateOf<Types?>(null) }

    fun conditions(edit: (SyncConditions) -> SyncConditions) =
        change { it.copy(conditions = edit(it.conditions ?: usualConditions)) }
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
        Conditions(settings.conditions ?: usualConditions, ::conditions, onNetworks)
    }
    SectionTitle(R.string.option_files)
    Row(
        title = stringResource(R.string.option_both),
        icon = R.drawable.ic_swap_horiz,
        detail = stringResource(settings.conflictRule.words()),
        onClick = { asks = Chooses.BOTH_CHANGED },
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
        onClick = { asks = Chooses.TRASH },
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
        onClick = { asks = Chooses.FILTER },
    )
    Row(
        title = stringResource(R.string.option_largest),
        icon = R.drawable.ic_draft,
        detail = largest(context, settings.maxFileSize),
        onClick = { asks = Chooses.LARGEST },
    )
    Toggle(R.string.option_git, R.string.option_git_note, R.drawable.ic_fork_right, settings.includeGit) { on ->
        change { it.copy(includeGit = on) }
    }
    SectionTitle(R.string.option_safety)
    Row(
        title = stringResource(R.string.option_guard),
        icon = R.drawable.ic_warning,
        detail = stringResource(R.string.option_guard_at, settings.guardPercent.toInt()),
        onClick = { asks = Chooses.GUARD },
    )
    if (!isNew) {
        Toggle(
            R.string.option_review,
            R.string.option_review_note,
            R.drawable.ic_list,
            settings.reviewFirstRun,
        ) { on -> change { it.copy(reviewFirstRun = on) } }
    }
    val close = { asks = null }
    when (asks) {
        Chooses.LARGEST -> {
            OneOf(
                R.string.option_largest,
                // As lists of one: no limit is an answer too.
                (listOf(null) + SIZES.including(settings.maxFileSize)).map { listOf(it) to largest(context, it) },
                listOf(settings.maxFileSize),
                close,
                onOther = { types = Types.LARGEST },
            ) { (size) -> change { it.copy(maxFileSize = size) } }
        }

        Chooses.GUARD -> {
            val now = settings.guardPercent.toInt()
            OneOf(
                R.string.option_guard,
                SHARES.including(now).map { it to stringResource(R.string.option_guard_at, it) },
                now,
                close,
                onOther = { types = Types.GUARD },
            ) { share -> change { it.copy(guardPercent = share.toUByte()) } }
        }

        Chooses.BOTH_CHANGED -> {
            OneOf(
                R.string.option_both,
                ConflictRule.entries.map { it to stringResource(it.words()) },
                settings.conflictRule,
                close,
            ) { rule -> change { it.copy(conflictRule = rule) } }
        }

        Chooses.TRASH -> {
            val now = if (settings.useTrash) settings.trashDays else 0u
            val choices =
                TRASH_DAYS.including(now.takeIf { it > 0u }).map {
                    it to pluralStringResource(R.plurals.option_trash_days, it.toInt(), it.toInt())
                } + (0u to stringResource(R.string.option_trash_off))
            OneOf(R.string.trash_title, choices, now, close, onOther = { types = Types.TRASH }) { days ->
                change { if (days == 0u) it.copy(useTrash = false) else it.copy(useTrash = true, trashDays = days) }
            }
        }

        Chooses.FILTER -> {
            FilterDialog(settings.filterText, close) { text -> change { it.copy(filterText = text) } }
        }

        null -> {}
    }
    val typed = { types = null }
    when (types) {
        Types.LARGEST -> {
            val now = settings.maxFileSize?.let { (it / MEGABYTE).toInt() }
            NumberDialog(R.string.option_largest, R.string.limit_megabytes, MEGABYTES, now, typed) { size ->
                change { it.copy(maxFileSize = size.toULong() * MEGABYTE) }
            }
        }

        Types.GUARD -> {
            NumberDialog(
                R.string.option_guard,
                R.string.limit_percent,
                PERCENT,
                settings.guardPercent.toInt(),
                typed,
            ) { share -> change { it.copy(guardPercent = share.toUByte()) } }
        }

        Types.TRASH -> {
            NumberDialog(R.string.trash_title, R.string.limit_days, DAYS, settings.trashDays.toInt(), typed) { days ->
                change { it.copy(useTrash = true, trashDays = days.toUInt()) }
            }
        }

        null -> {}
    }
}

/** The values offered, with the one that is set when it is none of them. */
internal fun <T : Comparable<T>> List<T>.including(now: T?): List<T> =
    if (now == null || now in this) this else (this + now).sorted()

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

private const val MEGABYTE = 1_000_000uL
private val SIZES = listOf(10uL, 50uL, 100uL, 500uL, 1000uL, 4000uL).map { it * MEGABYTE }
private val SHARES = listOf(5, 10, 25, 50, 75, 100)
private val TRASH_DAYS = listOf(7u, 30u, 90u, 365u)

/** What can be typed, as on an iPhone. */
internal val MEGABYTES = 1..100_000
internal val PERCENT = 5..100
internal val DAYS = 1..365

@StringRes
private fun ConflictRule.words(): Int =
    when (this) {
        ConflictRule.KEEP_BOTH -> R.string.rule_both
        ConflictRule.NEWEST_WINS -> R.string.rule_newest
        ConflictRule.HUB_WINS -> R.string.rule_first
        ConflictRule.TARGET_WINS -> R.string.rule_other
    }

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
