package com.roadwaffle.ferry.ui.syncs

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.rememberUnattended
import com.roadwaffle.ferry.ui.common.switched
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.words.scheduleWords
import uniffi.ferry_ffi.SyncTrigger

/** What a schedule can be set to: the core's least is fifteen minutes, and so is Android's. */
private val intervals = listOf(15u, 30u, 60u, 120u, 180u, 360u, 720u)

val SyncTrigger.isSchedule: Boolean
    get() = this is SyncTrigger.Every || this is SyncTrigger.Daily || this is SyncTrigger.Cron

/** The one schedule that is set here; any other, such as one from the command line, has a row of its own. */
val List<SyncTrigger>.ownSchedule: SyncTrigger?
    get() = firstOrNull { it is SyncTrigger.Every || it is SyncTrigger.Daily }

/** The triggers with this schedule in place of the one that is set here; `null` for none. Every other one stays. */
fun List<SyncTrigger>.withSchedule(schedule: SyncTrigger?): List<SyncTrigger> {
    val old = ownSchedule
    return (if (old == null) this else this - old) + listOfNotNull(schedule)
}

/** The triggers with this one or without it. */
fun List<SyncTrigger>.with(
    trigger: SyncTrigger,
    on: Boolean,
): List<SyncTrigger> = filterNot { it::class == trigger::class } + if (on) listOf(trigger) else emptyList()

/** When a sync runs by itself: on a schedule, when a file changes, when Ferry opens. */
@Composable
fun WhenRows(
    triggers: List<SyncTrigger>,
    /** Whether other apps may start syncs at all. */
    appsMayAsk: Boolean = false,
    onChange: (List<SyncTrigger>) -> Unit,
) {
    val context = LocalContext.current
    var chooses by remember { mutableStateOf(false) }
    val unattended = rememberUnattended()
    val schedule = triggers.ownSchedule
    Column {
        Row(
            title = stringResource(R.string.when_schedule),
            icon = R.drawable.ic_schedule,
            detail = schedule?.scheduleWords(context) ?: stringResource(R.string.when_never),
            modifier = Modifier.testTag("schedule"),
            onClick = { chooses = true },
        )
        for (other in triggers.filter { it.isSchedule && it != schedule }) {
            Row(
                title = other.scheduleWords(context).orEmpty(),
                icon = R.drawable.ic_schedule,
                detail = stringResource(R.string.schedule_also),
                trailing = { SymbolButton(R.drawable.ic_close, R.string.remove) { onChange(triggers - other) } },
            )
        }
        val changes = triggers.any { it is SyncTrigger.OnChange }
        Row(
            title = stringResource(R.string.when_change),
            icon = R.drawable.ic_smartphone,
            detail = stringResource(R.string.when_change_body),
            modifier = Modifier.switched(changes),
            onClick = { onChange(triggers.with(NewSyncModel.onChange, !changes)) },
            trailing = { Switch(changes, onCheckedChange = null) },
        )
        val opens = SyncTrigger.OnOpen in triggers
        Row(
            title = stringResource(R.string.when_open),
            icon = R.drawable.ic_sync,
            modifier = Modifier.switched(opens),
            onClick = { onChange(triggers.with(SyncTrigger.OnOpen, !opens)) },
            trailing = { Switch(opens, onCheckedChange = null) },
        )
        val asked = SyncTrigger.Automation in triggers
        if (asked || appsMayAsk) {
            Row(
                title = stringResource(R.string.when_app),
                icon = R.drawable.ic_smartphone,
                onClick = { onChange(triggers.with(SyncTrigger.Automation, !asked)) },
                trailing = { Switch(asked, onCheckedChange = null) },
            )
        }
        if (triggers.none { it.isSchedule }) Note(stringResource(R.string.when_server_note))
        HelpLink(HelpTopic.BACKGROUND, words = R.string.help_background)
    }
    if (chooses) {
        ScheduleDialog(schedule, onDismiss = { chooses = false }) {
            onChange(triggers.withSchedule(it))
            if (it != null) unattended()
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ScheduleDialog(
    current: SyncTrigger?,
    onDismiss: () -> Unit,
    onChoose: (SyncTrigger?) -> Unit,
) {
    val context = LocalContext.current
    var asksTime by remember { mutableStateOf(false) }
    val daily = current as? SyncTrigger.Daily
    // Nightly at two, until another time is chosen.
    val time = rememberTimePickerState(daily?.hour?.toInt() ?: 2, daily?.minute?.toInt() ?: 0)
    val choose = { schedule: SyncTrigger? ->
        onDismiss()
        onChoose(schedule)
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            if (asksTime) {
                TextButton({ choose(SyncTrigger.Daily(time.hour.toUByte(), time.minute.toUByte())) }) {
                    Text(stringResource(R.string.ok))
                }
            }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(if (asksTime) R.string.when_daily else R.string.when_schedule)) },
        text = {
            if (asksTime) {
                TimePicker(time)
            } else {
                LazyColumn(Modifier.heightIn(max = 440.dp).testTag("schedules")) {
                    item { RadioChoice(stringResource(R.string.when_never), current == null) { choose(null) } }
                    items(intervals) { minutes ->
                        val each = SyncTrigger.Every(minutes)
                        RadioChoice(each.scheduleWords(context).orEmpty(), current == each) { choose(each) }
                    }
                    item { RadioChoice(stringResource(R.string.when_daily), daily != null) { asksTime = true } }
                }
            }
        },
    )
}

@Composable
internal fun RadioChoice(
    title: String,
    selected: Boolean,
    onClick: () -> Unit,
) = ListItem(
    modifier =
        Modifier
            .fillMaxWidth()
            .selectable(selected, role = Role.RadioButton, onClick = onClick),
    leadingContent = { RadioButton(selected, onClick = null) },
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
) { Text(title) }
