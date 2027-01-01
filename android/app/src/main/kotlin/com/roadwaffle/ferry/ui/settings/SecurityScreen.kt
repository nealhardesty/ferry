package com.roadwaffle.ferry.ui.settings

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppLock
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LockChange
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.lock.PinPurpose
import com.roadwaffle.ferry.ui.syncs.OneOf
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.launch
import java.util.Locale

/** When a vault locks by itself: what the setting and each vault offer, in seconds. */
internal val VAULT_DELAYS = listOf(60L, 300L, 600L, 1800L, 3600L)
internal const val VAULT_LOCK_AFTER = "security.vault_lock_after_secs"

/** "10 minutes", "1 hour", in the phone's language. */
internal fun lasting(seconds: Long): String {
    val (count, unit) =
        if (seconds % HOUR == 0L) seconds / HOUR to MeasureUnit.HOUR else seconds / MINUTE to MeasureUnit.MINUTE
    return MeasureFormat
        .getInstance(Locale.getDefault(), MeasureFormat.FormatWidth.WIDE)
        .format(Measure(count, unit))
}

private const val HOUR = 3600L
private const val MINUTE = 60L

/** Security (SPEC §14.3, §18): who may open Ferry, and when vaults lock. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SecurityScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onPin: (PinPurpose) -> Unit,
    onVault: (Long) -> Unit,
) {
    val lock by ferry.lock.state.collectAsStateWithLifecycle()
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<Problem?>(null) }
    var words by remember { mutableStateOf<Int?>(null) }
    var asksWhen by remember { mutableStateOf(false) }
    var asksVaults by remember { mutableStateOf(false) }
    var vaultsAfter by remember { mutableStateOf<Long?>(null) }
    LifecycleResumeEffect(Unit) {
        ferry.lock.look()
        onPauseOrDispose {}
    }
    LaunchedEffect(Unit) { quietly { vaultsAfter = ferry.core.settingInt(VAULT_LOCK_AFTER) } }

    fun took(result: LockChange) {
        words =
            when (result) {
                LockChange.NoPasscode -> R.string.lock_needs_passcode
                LockChange.Refused -> R.string.lock_refused
                else -> null
            }
        problem = (result as? LockChange.Failed)?.problem
    }

    fun turn() {
        if (lock.enabled && lock.pin) return onPin(PinPurpose.SWITCH_OFF)
        val on = !lock.enabled
        scope.launch { took(ferry.lock.turn(on)) }
    }

    @Composable
    fun after(seconds: Long) = if (seconds == 0L) stringResource(R.string.lock_at_once) else lasting(seconds)
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(R.string.security_title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        LazyColumn(Modifier.padding(padding).testTag("security"), contentPadding = readable()) {
            item {
                SectionTitle(R.string.lock_name)
                Row(
                    title = stringResource(R.string.lock_name),
                    icon = R.drawable.ic_lock,
                    detail =
                        stringResource(
                            when {
                                lock.biometrics -> R.string.lock_line_finger
                                lock.pin -> R.string.lock_line_pin
                                else -> R.string.lock_line_passcode
                            },
                        ),
                    onClick = ::turn,
                    trailing = { Switch(lock.enabled, onCheckedChange = null) },
                )
                words?.let { Note(stringResource(it)) }
                if (lock.enabled) {
                    Row(
                        title = stringResource(R.string.lock_after),
                        icon = R.drawable.ic_schedule,
                        detail = after(lock.after),
                        onClick = { asksWhen = true },
                    )
                }
                Note(stringResource(R.string.lock_note))
                if (lock.enabled) {
                    SectionTitle(R.string.pin_section)
                    if (lock.pin) {
                        Row(
                            title = stringResource(R.string.pin_change),
                            icon = R.drawable.ic_edit,
                            onClick = { onPin(PinPurpose.CHANGE) },
                        )
                        Row(
                            title = stringResource(R.string.pin_use_passcode),
                            icon = R.drawable.ic_smartphone,
                            onClick = { onPin(PinPurpose.USE_PASSCODE) },
                        )
                        Note(stringResource(R.string.pin_note_on))
                    } else {
                        Row(
                            title = stringResource(R.string.pin_use),
                            icon = R.drawable.ic_lock,
                            onClick = { onPin(PinPurpose.ADOPT) },
                        )
                        Note(stringResource(R.string.pin_note_off))
                    }
                }
                SectionTitle(R.string.vaults)
                Row(
                    title = stringResource(R.string.vaults_after),
                    icon = R.drawable.ic_schedule,
                    detail = vaultsAfter?.let { lasting(it) }.orEmpty(),
                    onClick = { asksVaults = true },
                )
            }
            items(places.vaults, key = { it.vault.id }) { vault ->
                Row(
                    title = vault.vault.name,
                    icon = if (vault.unlocked) R.drawable.ic_lock_open else R.drawable.ic_lock,
                    detail = stringResource(if (vault.unlocked) R.string.vault_unlocked else R.string.vault_locked),
                    onClick = { onVault(vault.vault.id) },
                )
            }
            if (places.vaults.isNotEmpty()) {
                item {
                    val some = places.vaults.any { it.unlocked }
                    Row(
                        title = stringResource(R.string.vaults_lock_all),
                        icon = R.drawable.ic_lock,
                        detail = if (some) null else stringResource(R.string.vaults_all_locked),
                        onClick =
                            if (some) {
                                {
                                    scope.launch {
                                        runCatching { ferry.core.lockAllVaults() }
                                            .onFailure { problem = it.problem() }
                                        ferry.places.reload()
                                    }
                                }
                            } else {
                                null
                            },
                    )
                }
            }
            item { HelpLink(HelpTopic.APP_LOCK) }
        }
    }
    if (asksWhen) {
        OneOf(R.string.lock_after, AppLock.DELAYS.map { it to after(it) }, lock.after, { asksWhen = false }) {
            scope.launch { took(ferry.lock.applyAfter(it)) }
        }
    }
    if (asksVaults) {
        OneOf(R.string.vaults_after, VAULT_DELAYS.map { it to lasting(it) }, vaultsAfter, { asksVaults = false }) {
            scope.launch {
                runCatching { ferry.core.setSettingInt(VAULT_LOCK_AFTER, it) }
                    .onSuccess { _ -> vaultsAfter = it }
                    .onFailure { error -> problem = error.problem() }
            }
        }
    }
    ProblemDialog(problem, { problem = null })
}
