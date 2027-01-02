package com.roadwaffle.ferry.ui.settings

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.SettingsState
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The settings a screen shows, and the way to change them from it. What the core refuses is said on that screen. */
@Stable
internal class Settings(
    private val ferry: Ferry,
    private val scope: CoroutineScope,
    state: State<SettingsState>,
) {
    val now by state
    var problem by mutableStateOf<Problem?>(null)

    fun set(
        key: String,
        json: String,
    ) = attempt { ferry.settings.set(key, json) }

    fun setText(
        key: String,
        text: String,
    ) = attempt { ferry.settings.setText(key, text) }

    private fun attempt(work: suspend () -> Unit) {
        scope.launch {
            try {
                work()
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                problem = error.problem()
            }
        }
    }
}

@Composable
internal fun rememberSettings(ferry: Ferry): Settings {
    val scope = rememberCoroutineScope()
    val state = ferry.settings.state.collectAsStateWithLifecycle()
    val settings = remember(ferry, state) { Settings(ferry, scope, state) }
    ProblemDialog(settings.problem, { settings.problem = null })
    return settings
}

/** One screen behind a row of Settings. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SettingsPage(
    @StringRes title: Int,
    tag: String,
    onBack: () -> Unit,
    content: @Composable () -> Unit,
) = Scaffold(topBar = {
    TopAppBar(title = { Text(stringResource(title)) }, navigationIcon = { BackButton(onBack) })
}) { padding ->
    LazyColumn(Modifier.padding(padding).testTag(tag), contentPadding = readable()) { item { content() } }
}

/** A row that is a switch as a whole, and is read aloud as one. */
@Composable
internal fun SwitchRow(
    @StringRes title: Int,
    @DrawableRes icon: Int,
    on: Boolean,
    detail: String? = null,
    onChange: (Boolean) -> Unit,
) = Row(
    title = stringResource(title),
    icon = icon,
    modifier = Modifier.toggleable(on, role = Role.Switch, onValueChange = onChange),
    detail = detail,
    trailing = { Switch(on, onCheckedChange = null) },
)

@Composable
internal fun Settings.Switch(
    key: String,
    @StringRes title: Int,
    @DrawableRes icon: Int,
) = SwitchRow(title, icon, now.isOn(key)) { set(key, "$it") }

/** A setting with a few answers: the one in force under its name, and the others one tap further. */
@Composable
internal fun Settings.Choice(
    key: String,
    @StringRes title: Int,
    @DrawableRes icon: Int,
    /** What can be chosen, as the core keeps it, and each in words. */
    answers: List<Pair<String, String>>,
) {
    var asks by remember { mutableStateOf(false) }
    val current = now.values[key]
    Row(
        title = stringResource(title),
        icon = icon,
        detail = answers.firstOrNull { it.first == current }?.second ?: current.orEmpty(),
        onClick = { asks = true },
    )
    if (asks) OneOf(title, answers, current, { asks = false }) { set(key, it) }
}
