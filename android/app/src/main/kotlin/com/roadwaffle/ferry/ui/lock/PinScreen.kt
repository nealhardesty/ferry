package com.roadwaffle.ferry.ui.lock

import androidx.annotation.Keep
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LockChange
import com.roadwaffle.ferry.runtime.PinChange
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ProblemDialog
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import kotlinx.coroutines.launch

/** What a PIN is typed for. */
@Keep
enum class PinPurpose(
    @param:StringRes val title: Int,
) {
    ADOPT(R.string.pin_use),
    CHANGE(R.string.pin_change),
    USE_PASSCODE(R.string.pin_use_passcode),
    SWITCH_OFF(R.string.lock_off_title),
}

private enum class PinStage { WARNING, CURRENT, NEW, AGAIN }

/** Sets a PIN of Ferry's own, changes it, or takes it away (SPEC §14.3). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PinScreen(
    ferry: Ferry,
    purpose: PinPurpose,
    onBack: () -> Unit,
) {
    val lock = ferry.lock
    val state by lock.state.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    // None of this is saved: it would leave the app with the PIN in it.
    var stage by remember { mutableStateOf(if (purpose == PinPurpose.ADOPT) PinStage.WARNING else PinStage.CURRENT) }
    var digits by remember { mutableStateOf("") }
    var current by remember { mutableStateOf("") }
    var fresh by remember { mutableStateOf("") }
    var words by remember { mutableStateOf<@Composable () -> String>({ "" }) }
    var waitUntil by remember { mutableStateOf<Long?>(null) }
    var working by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    var wrong by rememberSaveable { mutableIntStateOf(0) }

    fun took(
        result: LockChange,
        done: () -> Unit,
    ) {
        words = { "" }
        when (result) {
            LockChange.Done -> {
                done()
            }

            is LockChange.WrongPin -> {
                stage = PinStage.CURRENT
                wrong += 1
                words = { wrongPin(result.left) }
                waitUntil = result.waitUntil
            }

            LockChange.Refused -> {
                words = { stringResource(R.string.lock_refused) }
            }

            LockChange.NoPasscode -> {
                words = { stringResource(R.string.lock_needs_passcode) }
            }

            LockChange.Cancelled -> {}

            is LockChange.Failed -> {
                problem = result.problem
            }
        }
    }

    fun next() {
        val typed = digits
        digits = ""
        words = { "" }
        when (stage) {
            PinStage.WARNING -> {}

            PinStage.NEW -> {
                fresh = typed
                stage = PinStage.AGAIN
            }

            PinStage.AGAIN if typed != fresh -> {
                stage = PinStage.NEW
                wrong += 1
                words = { stringResource(R.string.pin_different) }
            }

            else -> {
                working = true
                scope.launch {
                    if (stage == PinStage.CURRENT && purpose == PinPurpose.CHANGE) {
                        took(lock.check(typed)) {
                            current = typed
                            stage = PinStage.NEW
                        }
                    } else {
                        val result =
                            when (purpose) {
                                PinPurpose.ADOPT -> lock.adopt(typed)
                                PinPurpose.CHANGE -> lock.change(PinChange.NewPin(typed), current)
                                PinPurpose.USE_PASSCODE -> lock.change(PinChange.UsePasscode, typed)
                                PinPurpose.SWITCH_OFF -> lock.change(PinChange.SwitchOff, typed)
                            }
                        took(result, onBack)
                    }
                    working = false
                }
            }
        }
    }
    Scaffold(topBar = {
        TopAppBar(title = { Text(stringResource(purpose.title)) }, navigationIcon = { BackButton(onBack) })
    }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .padding(bottom = 24.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterHorizontally,
        ) {
            if (stage == PinStage.WARNING) {
                Warning(state.biometrics) { stage = PinStage.NEW }
                return@Column
            }
            Text(
                stringResource(
                    when (stage) {
                        PinStage.NEW -> R.string.pin_choose
                        PinStage.AGAIN -> R.string.pin_again
                        else -> R.string.pin_current
                    },
                ),
                Modifier.padding(top = 12.dp).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
            )
            val until = waitUntil
            if (until != null && stage == PinStage.CURRENT) {
                PinWait(until) { waitUntil = null }
            } else {
                LockWords(words().ifEmpty { if (stage == PinStage.NEW) stringResource(R.string.pin_length) else "" })
            }
            PinPad(
                digits,
                { digits = it },
                stringResource(
                    when {
                        stage == PinStage.NEW || (stage == PinStage.CURRENT && purpose == PinPurpose.CHANGE) -> {
                            R.string.pin_next
                        }

                        purpose == PinPurpose.SWITCH_OFF -> {
                            R.string.lock_off
                        }

                        purpose == PinPurpose.USE_PASSCODE -> {
                            R.string.pin_remove
                        }

                        else -> {
                            R.string.pin_set
                        }
                    },
                ),
                enabled = !working && (until == null || stage != PinStage.CURRENT),
                onDone = ::next,
                wrong = wrong,
            )
        }
    }
    ProblemDialog(problem, { problem = null })
}

/** Said before there is a PIN: afterwards nothing helps who has forgotten it. */
@Composable
private fun Warning(
    biometrics: Boolean,
    onGo: () -> Unit,
) {
    Row(title = stringResource(R.string.pin_point_passcode), icon = R.drawable.ic_smartphone, lines = 6)
    if (biometrics) {
        Row(title = stringResource(R.string.pin_point_finger), icon = R.drawable.ic_fingerprint, lines = 6)
    }
    Row(title = stringResource(R.string.pin_point_wait), icon = R.drawable.ic_schedule, lines = 6)
    Card(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
    ) {
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(6.dp)) {
            Text(stringResource(R.string.pin_no_reset), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.pin_no_reset_body), style = MaterialTheme.typography.bodyMedium)
        }
    }
    Button(onGo, Modifier.testTag("pin-go")) { Text(stringResource(R.string.pin_choose)) }
}
