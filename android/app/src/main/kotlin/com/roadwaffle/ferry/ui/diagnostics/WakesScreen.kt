package com.roadwaffle.ferry.ui.diagnostics

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Allowance
import com.roadwaffle.ferry.runtime.Background
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.NextWake
import com.roadwaffle.ferry.runtime.ProcessExit
import com.roadwaffle.ferry.runtime.WakeEntry
import com.roadwaffle.ferry.ui.browse.share
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.batteryRequest
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.settings.SettingsPage
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bucketWords
import com.roadwaffle.ferry.words.ending
import com.roadwaffle.ferry.words.exitWords
import com.roadwaffle.ferry.words.historyText
import com.roadwaffle.ferry.words.icon
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.outcome
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.stamp
import com.roadwaffle.ferry.words.summary
import com.roadwaffle.ferry.words.title
import com.roadwaffle.ferry.words.took
import com.roadwaffle.ferry.words.words
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDate

/** What the screen shows, read again whenever it comes back. */
private data class Activity(
    val entries: List<WakeEntry>,
    val allowance: Allowance,
    val asks: List<NextWake>,
    val exits: List<ProcessExit>,
)

/**
 * Background Activity (SPEC §15.1, §15.2): each time Ferry worked while nobody looked, why, how long and how it
 * ended; above it what Android allows Ferry, which is why a sync is late when it is.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun WakesScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onOpen: (Long) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var looks by remember { mutableIntStateOf(0) }
    var now by remember { mutableStateOf<Activity?>(null) }
    var testing by remember { mutableStateOf(false) }
    var clears by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    LifecycleResumeEffect(Unit) {
        looks += 1
        onPauseOrDispose {}
    }
    LaunchedEffect(looks) {
        now =
            withContext(Dispatchers.IO) {
                Activity(
                    ferry.background.log
                        .entries()
                        .asReversed(),
                    Allowance.now(context),
                    runCatching { ferry.background.asks() }.getOrDefault(emptyList()),
                    runCatching { Allowance.exits(context) }.getOrDefault(emptyList()).take(EXITS),
                )
            }
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.wakes)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        val shown = now ?: return@Scaffold Waiting(Modifier.padding(padding))
        LazyColumn(Modifier.padding(padding).testTag("wakes"), contentPadding = readable()) {
            item { Allowed(shown.allowance) }
            item { Asked(shown.asks) }
            item { HelpLink(HelpTopic.BACKGROUND, words = R.string.help_background) }
            item { SectionTitle(R.string.wakes_history) }
            item {
                Note(
                    shown.entries.takeIf { it.isNotEmpty() }?.let { summary(context, it) }
                        ?: stringResource(R.string.wakes_empty),
                )
            }
            item {
                if (testing) {
                    Row(
                        title = stringResource(R.string.wakes_testing),
                        icon = R.drawable.ic_sync,
                        leading = { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) },
                    )
                } else {
                    Row(
                        title = stringResource(R.string.wakes_test),
                        icon = R.drawable.ic_play_circle,
                        detail = stringResource(R.string.wakes_test_note),
                        onClick = {
                            testing = true
                            scope.launch {
                                try {
                                    // In the process: what was begun goes on when the person leaves this screen.
                                    ferry.background.test()
                                } catch (error: Exception) {
                                    if (error.isCancelled()) throw error
                                    problem = error.problem()
                                } finally {
                                    testing = false
                                    looks += 1
                                }
                            }
                        },
                    )
                }
            }
            items(shown.entries, key = { it.id }) { WakeRow(it) { onOpen(it.id) } }
            if (shown.entries.isNotEmpty()) {
                item {
                    Row(
                        title = stringResource(R.string.wakes_share),
                        icon = R.drawable.ic_share,
                        detail = stringResource(R.string.wakes_share_note),
                        onClick = {
                            val file = shared(ferry, "Ferry-background-${LocalDate.now()}.txt")
                            file.writeText(historyText(context, shown.entries))
                            context.share(listOf(file), listOf(file.name))
                        },
                    )
                    Button(R.string.wakes_clear, destructive = true) { clears = true }
                }
            }
            if (shown.exits.isNotEmpty()) {
                item {
                    SectionTitle(R.string.exits_title)
                    for (exit in shown.exits) {
                        Row(
                            title = stringResource(exitWords(exit.reason)),
                            icon = R.drawable.ic_info,
                            detail = stamp(context, exit.atMs),
                        )
                    }
                    Note(stringResource(R.string.exits_note))
                }
            }
        }
    }
    if (clears) {
        ConfirmDialog(
            stringResource(R.string.wakes_clear_title),
            stringResource(R.string.wakes_clear_body),
            stringResource(R.string.wakes_clear_confirm),
            destructive = true,
            onDismiss = { clears = false },
        ) {
            ferry.background.log.clear()
            looks += 1
        }
    }
    ProblemDialog(problem, { problem = null })
}

private const val EXITS = 5

@Composable
private fun Allowed(allowance: Allowance) {
    val context = LocalContext.current
    SectionTitle(R.string.now_title)
    Row(
        title = stringResource(R.string.settings_asleep),
        icon = R.drawable.ic_bedtime,
        detail = stringResource(if (allowance.asleep) R.string.settings_asleep_on else R.string.wakes_asleep_off),
        onClick = if (allowance.asleep) null else ({ context.startActivity(context.batteryRequest()) }),
    )
    if (allowance.restricted) {
        Row(
            title = stringResource(R.string.wakes_restricted),
            icon = R.drawable.ic_warning,
            detail = stringResource(R.string.wakes_restricted_body),
            onClick = context::openOwnPage,
        )
    }
    Fact(R.string.wakes_bucket, stringResource(bucketWords(allowance.bucket)), R.drawable.ic_schedule)
    if (allowance.batterySaver) {
        Fact(R.string.wakes_saver, stringResource(R.string.wakes_saver_body), R.drawable.ic_battery_charging_full)
    }
    if (allowance.dataSaver) {
        Fact(R.string.wakes_data_saver, stringResource(R.string.wakes_data_saver_body), R.drawable.ic_swap_vert)
    }
}

/** Android's page about Ferry, where its use of the battery is chosen. */
private fun Context.openOwnPage() =
    startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, "package:$packageName".toUri()))

@Composable
private fun Asked(asks: List<NextWake>) {
    val context = LocalContext.current
    SectionTitle(R.string.wakes_asked)
    if (asks.isEmpty()) return Note(stringResource(R.string.wakes_asked_none))
    asks.forEach { Note(it.words(context)) }
    Note(stringResource(R.string.wakes_asked_note))
}

@Composable
private fun WakeRow(
    entry: WakeEntry,
    onOpen: () -> Unit,
) {
    val context = LocalContext.current
    val under =
        listOfNotNull(
            stringResource(entry.source.title()),
            entry.took(context)?.let { stringResource(R.string.wake_took_line, it) },
        ).joinToString(" · ")
    Row(
        title = stamp(context, entry.startedMs),
        icon = entry.icon(),
        detail = entry.outcome(context) + "\n" + under,
        onClick = onOpen,
    )
}

/** One of them, with all there is to know. */
@Composable
internal fun WakeScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
) = SettingsPage(R.string.wakes_one, "wake", onBack) {
    val context = LocalContext.current
    val entry =
        remember(id) {
            ferry.background.log
                .entries()
                .firstOrNull { it.id == id }
        } ?: return@SettingsPage Note(stringResource(R.string.wakes_empty))
    Fact(R.string.wake_by, stringResource(entry.source.title()))
    Fact(R.string.wake_at, stamp(context, entry.startedMs), R.drawable.ic_schedule)
    Fact(
        R.string.wake_time,
        stringResource(if (entry.held) R.string.wake_time_held else R.string.wake_time_job),
        R.drawable.ic_schedule,
    )
    entry.took(context)?.let { Fact(R.string.wake_took, it, R.drawable.ic_schedule) }
    entry.ending(context)?.let { Fact(R.string.wake_unfinished, it, R.drawable.ic_warning) }
    entry.failure?.let { Fact(R.string.wake_failed, it, R.drawable.ic_error) }
    entry.device?.let { device ->
        SectionTitle(R.string.wake_device)
        Fact(R.string.now_network, stringResource(device.words()), R.drawable.ic_wifi)
        Fact(
            R.string.wake_power,
            stringResource(if (device.onPower) R.string.wake_charging else R.string.wake_battery),
            R.drawable.ic_battery_charging_full,
        )
        if (device.saver) Fact(R.string.wakes_saver, stringResource(R.string.tell_on), R.drawable.ic_info)
    }
    SectionTitle(R.string.wake_ran)
    if (entry.ran.isEmpty()) Note(stringResource(R.string.wake_nothing))
    entry.ran.forEach { Row(title = it.name, icon = R.drawable.ic_sync, detail = it.words(context)) }
    SectionTitle(R.string.wake_waited)
    if (entry.waiting.isEmpty()) Note(stringResource(R.string.wake_nothing))
    entry.waiting.forEach { Row(title = it.name, icon = R.drawable.ic_schedule, detail = it.words(context)) }
    SectionTitle(R.string.wake_next)
    Note(entry.nextMs?.let { stamp(context, it) } ?: stringResource(R.string.wake_next_none))
}
