package com.roadwaffle.ferry.ui.automation

import android.content.ClipData
import android.os.PersistableBundle
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.askable
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch

/** Settings, Automation (SPEC §21.2): whether other apps may start syncs, and what they need for it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AutomationScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val clipboard = LocalClipboard.current
    val pages = LocalUriHandler.current
    val scope = rememberCoroutineScope()
    val syncs by ferry.syncs.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val last by ferry.automation.last.collectAsStateWithLifecycle()
    var allowed by remember { mutableStateOf(false) }
    var copied by remember { mutableStateOf<String?>(null) }
    var renews by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    LaunchedEffect(Unit) { quietly { allowed = ferry.automation.isAllowed() } }

    fun attempt(work: suspend () -> Unit) {
        scope.launch { runCatching { work() }.onFailure { problem = it.problem() } }
    }

    fun copy(
        what: String,
        secret: Boolean,
        words: suspend () -> String,
    ) = attempt {
        val clip = ClipData.newPlainText("", words())
        if (secret) clip.description.extras = PersistableBundle().apply { putBoolean(IS_SENSITIVE, true) }
        clipboard.setClipEntry(ClipEntry(clip))
        copied = what
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.automation_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("automation"), contentPadding = readable()) {
            item {
                AllowRow(allowed) {
                    val on = !allowed
                    attempt {
                        ferry.automation.allow(on)
                        allowed = on
                    }
                }
            }
            if (!allowed) return@LazyColumn
            item {
                SectionTitle(R.string.automation_how)
                Note(stringResource(R.string.automation_plugin))
                Row(
                    title = stringResource(R.string.automation_guide),
                    icon = R.drawable.ic_open_in_new,
                    detail = stringResource(R.string.automation_guide_line),
                    lines = 3,
                    onClick = { attempt { pages.openUri(GUIDE) } },
                )
                Row(
                    title = stringResource(R.string.automation_key),
                    icon = R.drawable.ic_lock,
                    detail =
                        stringResource(
                            if (copied == KEY) R.string.automation_copied else R.string.automation_key_body,
                        ),
                    lines = 3,
                    onClick = { copy(KEY, secret = true) { ferry.automation.key() } },
                )
                Row(
                    title = stringResource(R.string.automation_new_key),
                    icon = R.drawable.ic_refresh,
                    onClick = { renews = true },
                )
                last?.let {
                    val words = if (it.taken) R.string.automation_taken else R.string.automation_refused
                    Row(
                        title = stringResource(R.string.automation_last),
                        icon = R.drawable.ic_history,
                        detail = stringResource(words, ago(context, it.at)),
                        lines = 3,
                    )
                }
                SectionTitle(R.string.automation_numbers)
                if (syncs.loaded && syncs.syncs.isEmpty()) Note(stringResource(R.string.automation_no_syncs))
            }

            fun numbers(
                of: String,
                icon: Int,
                named: List<Pair<Long, String>>,
            ) = items(named, key = { "$of-${it.first}" }) { (number, name) ->
                val what = "$of-$number"
                Row(
                    title = name,
                    icon = icon,
                    detail =
                        if (copied == what) {
                            stringResource(R.string.automation_copied)
                        } else {
                            stringResource(R.string.automation_number, number)
                        },
                    onClick = { copy(what, secret = false) { "$number" } },
                )
            }
            numbers("sync", R.drawable.ic_sync, syncs.syncs.map { it.sync.id to it.sync.settings.name })
            if (places.vaults.isNotEmpty()) item { SectionTitle(R.string.automation_vault_numbers) }
            numbers("vault", R.drawable.ic_lock, places.vaults.map { it.vault.id to it.vault.name })
            val folders = places.askable
            if (folders.isNotEmpty()) item { SectionTitle(R.string.automation_favorite_numbers) }
            numbers("favorite", R.drawable.ic_star, folders.map { it.id to it.name })
        }
    }
    if (renews) {
        ConfirmDialog(
            title = stringResource(R.string.automation_new_key_title),
            body = stringResource(R.string.automation_new_key_body),
            confirm = stringResource(R.string.automation_new_key),
            onDismiss = { renews = false },
        ) {
            attempt {
                ferry.automation.newKey()
                copied = null
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}

/** The switch, and all it allows. */
@Composable
internal fun AllowRow(
    allowed: Boolean,
    onClick: () -> Unit,
) {
    Row(
        title = stringResource(R.string.automation_allow),
        icon = R.drawable.ic_play_circle,
        onClick = onClick,
        trailing = { Switch(allowed, onCheckedChange = null) },
    )
    Note(stringResource(R.string.automation_allow_note))
}

private const val KEY = "key"
private const val GUIDE = "https://github.com/nealhardesty/ferry/blob/master/docs/guides/automation-android.md"

/** `ClipDescription.EXTRA_IS_SENSITIVE`, by its value: Android has the name since 13, and 12 passes over it. */
private const val IS_SENSITIVE = "android.content.extra.IS_SENSITIVE"
