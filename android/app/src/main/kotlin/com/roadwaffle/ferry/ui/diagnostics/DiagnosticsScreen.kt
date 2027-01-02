package com.roadwaffle.ferry.ui.diagnostics

import android.content.Context
import android.os.Debug
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavGraphBuilder
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.runtime.SelfTestState
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.settings.Choice
import com.roadwaffle.ferry.ui.settings.SettingsPage
import com.roadwaffle.ferry.ui.settings.rememberSettings
import com.roadwaffle.ferry.ui.wide.Navigator
import com.roadwaffle.ferry.ui.wide.composable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.title
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import uniffi.ferry_ffi.DatabaseReport
import uniffi.ferry_ffi.LogInfo
import uniffi.ferry_ffi.SelfTestCheck
import uniffi.ferry_ffi.StartReport
import java.io.File

/** Settings › Diagnostics, and the screens behind it. */
@Serializable data object DiagnosticsRoute

@Serializable data object WakesRoute

@Serializable data class WakeRoute(
    val id: Long,
)

@Serializable data object LogRoute

@Serializable data object ReportRoute

fun NavGraphBuilder.diagnostics(
    ferry: Ferry,
    nav: Navigator,
    back: () -> Unit,
) {
    composable<DiagnosticsRoute> { DiagnosticsScreen(ferry, back) { nav.navigate(it) } }
    composable<WakesRoute> { WakesScreen(ferry, back) { nav.navigate(WakeRoute(it)) } }
    composable<WakeRoute> { WakeScreen(ferry, it.toRoute<WakeRoute>().id, back) }
    composable<LogRoute> { LogScreen(ferry, back) }
    composable<ReportRoute> { ReportScreen(ferry, back) }
}

/** Where what is shared from here is written: a folder other apps are given files from, one at a time. */
internal fun shared(
    ferry: Ferry,
    name: String,
): File = File(File(ferry.folders.caches, "ops/shared").apply { mkdirs() }, name)

/** How Ferry itself is doing (SPEC §16.2): what it did while closed, its own checks, its log, and a page to send. */
@Composable
internal fun DiagnosticsScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onPage: (Any) -> Unit,
) = SettingsPage(R.string.diagnostics, "diagnostics", onBack) {
    Row(
        title = stringResource(R.string.wakes),
        icon = R.drawable.ic_bedtime,
        detail = stringResource(R.string.wakes_line),
        onClick = { onPage(WakesRoute) },
    )
    SectionTitle(R.string.report_title)
    Row(
        title = stringResource(R.string.report),
        icon = R.drawable.ic_description,
        detail = stringResource(R.string.report_line),
        onClick = { onPage(ReportRoute) },
    )
    Note(stringResource(R.string.report_note))
    HelpLink(HelpTopic.TROUBLES)
    SelfTests(ferry)
    Now(ferry)
    Database(ferry)
    LastStart(ferry)
    Log(ferry) { onPage(LogRoute) }
}

@StringRes
private fun SelfTestCheck.title(): Int =
    when (this) {
        SelfTestCheck.RUNTIME -> R.string.test_core
        SelfTestCheck.SECRETS -> R.string.test_secrets
        else -> R.string.test_folders
    }

@Composable
private fun SelfTests(ferry: Ferry) {
    val state by ferry.selfTest.state.collectAsStateWithLifecycle()
    SectionTitle(R.string.test_title)
    for (check in SelfTestState.SHOWN) {
        val step = state.steps[check]
        val passed = step != null && step.failure == null
        Row(
            title = stringResource(check.title()),
            modifier = Modifier.semantics(mergeDescendants = true) {},
            // Never by color alone: the word is under the name.
            icon =
                when {
                    step == null -> R.drawable.ic_radio_button_unchecked
                    passed -> R.drawable.ic_check_circle
                    else -> R.drawable.ic_error
                },
            tint =
                if (step == null ||
                    passed
                ) {
                    MaterialTheme.colorScheme.onSurfaceVariant
                } else {
                    MaterialTheme.colorScheme.error
                },
            detail =
                stringResource(
                    when {
                        state.current == check -> R.string.test_running
                        step == null -> R.string.test_not_run
                        passed -> R.string.test_passed
                        else -> R.string.test_failed
                    },
                ),
        )
    }
    state.problem?.let { ProblemRow(it) }
    if (state.running) {
        Button(
            R.string.cancel,
            onClick = ferry.selfTest::stop,
        )
    } else {
        Button(R.string.test_run, onClick = ferry.selfTest::begin)
    }
}

@Composable
internal fun Button(
    @StringRes words: Int,
    destructive: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit,
) = TextButton(onClick, Modifier.padding(horizontal = 4.dp), enabled) {
    Text(
        stringResource(words),
        color = if (destructive && enabled) MaterialTheme.colorScheme.error else Color.Unspecified,
    )
}

/** A name and what it is now, read as one. */
@Composable
internal fun Fact(
    @StringRes name: Int,
    value: String,
    icon: Int = R.drawable.ic_info,
) = Row(
    title = stringResource(name),
    icon = icon,
    modifier = Modifier.semantics(mergeDescendants = true) {},
    detail = value,
)

@Composable
private fun Now(ferry: Ferry) {
    val context = LocalContext.current
    val tests by ferry.selfTest.state.collectAsStateWithLifecycle()
    // Looked at again after a self-test, which is when somebody wants to know.
    val memory by produceState<ULong?>(null, tests.running) {
        value = withContext(Dispatchers.Default) { Debug.getPss().toULong() * KB }
    }
    SectionTitle(R.string.now_title)
    Fact(R.string.now_memory, memory?.let { bytes(context, it) }.orEmpty())
    Fact(R.string.now_network, stringResource(remember { ferry.device.read().network }.title()), R.drawable.ic_wifi)
}

private const val KB = 1024u

@Composable
private fun Database(ferry: Ferry) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var report by remember { mutableStateOf<DatabaseReport?>(null) }
    var checking by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }

    suspend fun look(full: Boolean) {
        checking = full
        try {
            report = ferry.core.databaseReport(full)
            problem = null
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            problem = error.problem()
        } finally {
            checking = false
        }
    }
    LaunchedEffect(Unit) { look(full = false) }
    SectionTitle(R.string.database)
    report?.let {
        val facts =
            stringResource(
                R.string.database_facts,
                bytes(context, it.fileBytes + it.walBytes),
                it.schemaVersion.toInt(),
                it.sqliteVersion,
            )
        Row(
            title = stringResource(if (it.sound) R.string.database_sound else R.string.database_damaged),
            icon = if (it.sound) R.drawable.ic_check_circle else R.drawable.ic_error,
            modifier = Modifier.semantics(mergeDescendants = true) {}.testTag("database"),
            tint = if (it.sound) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
            detail = if (it.fullCheck) facts + "\n" + stringResource(R.string.database_checked) else facts,
        )
        if (!it.sound) Note(stringResource(R.string.database_damaged_note))
    }
    problem?.let { ProblemRow(it) }
    if (checking) {
        Row(
            title = stringResource(R.string.database_checking),
            icon = R.drawable.ic_sync,
            leading = { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) },
        )
    } else {
        Button(R.string.database_check) { scope.launch { look(full = true) } }
    }
    Note(stringResource(R.string.database_note))
}

/** What Ferry found when it started: after a crash, or a new version, this is where it shows. */
@Composable
private fun LastStart(ferry: Ferry) {
    val start by produceState<StartReport?>(null) { quietly { value = ferry.core.startReport() } }
    val found = start ?: return
    SectionTitle(R.string.start_title)
    Fact(
        R.string.database,
        when {
            found.databaseCreated -> {
                stringResource(R.string.start_created)
            }

            found.schemaBefore != found.schemaNow -> {
                stringResource(R.string.start_upgraded, found.schemaBefore.toInt(), found.schemaNow.toInt())
            }

            else -> {
                stringResource(R.string.start_opened)
            }
        },
    )
    val interrupted = (found.interruptedRuns + found.interruptedTransfers).toInt()
    if (interrupted > 0) Fact(R.string.start_interrupted, "$interrupted", R.drawable.ic_history)
}

@Composable
private fun Log(
    ferry: Ferry,
    onRead: () -> Unit,
) {
    val settings = rememberSettings(ferry)
    val detailed = settings.now.text(Keys.LOG_DETAIL) == "detailed"
    val context = LocalContext.current
    var info by remember { mutableStateOf<LogInfo?>(null) }
    var clears by remember { mutableStateOf(false) }
    var looks by remember { mutableStateOf(0) }
    LaunchedEffect(looks, detailed) { quietly { info = withContext(Dispatchers.IO) { ferry.core.logInfo() } } }
    SectionTitle(R.string.log)
    Row(
        title = stringResource(R.string.log_read),
        icon = R.drawable.ic_list,
        detail = info?.words(context).orEmpty(),
        onClick = onRead,
    )
    settings.Choice(
        Keys.LOG_DETAIL,
        R.string.log_detail,
        R.drawable.ic_edit,
        listOf(
            "\"normal\"" to stringResource(R.string.log_normal),
            "\"detailed\"" to stringResource(R.string.log_detailed),
        ),
    )
    Note(stringResource(if (detailed) R.string.log_contains_detailed else R.string.log_contains_normal))
    Button(R.string.log_clear, destructive = true) { clears = true }
    if (clears) {
        ConfirmDialog(
            stringResource(R.string.log_clear_title),
            stringResource(R.string.log_clear_body),
            stringResource(R.string.log_clear_confirm),
            destructive = true,
            onDismiss = { clears = false },
        ) {
            quietly { ferry.core.clearLog() }
            File(ferry.folders.caches, "ops/shared").deleteRecursively()
            looks += 1
        }
    }
}

@Composable
private fun LogInfo.words(context: Context): String {
    if (files == 0u) return stringResource(R.string.log_nothing)
    val count = files.toInt()
    return pluralStringResource(R.plurals.log_kept, count, count, bytes(context, bytes))
}
