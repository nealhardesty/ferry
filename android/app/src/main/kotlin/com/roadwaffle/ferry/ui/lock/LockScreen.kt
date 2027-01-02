package com.roadwaffle.ferry.ui.lock

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.LockProblem
import com.roadwaffle.ferry.runtime.LockState
import com.roadwaffle.ferry.ui.common.Symbol

/**
 * Everything of Ferry's, or the lock in its place (SPEC §14.3). While it is locked the rest is not there at all, rather
 * than there and covered: a dialog, a menu and a sheet are windows of their own, which no cover would be over. Where
 * one was comes back, as it does when Android ends the app and starts it again.
 */
@Composable
fun Guarded(
    ferry: Ferry,
    content: @Composable () -> Unit,
) {
    val state by ferry.lock.state.collectAsStateWithLifecycle()
    val kept = rememberSaveableStateHolder()
    // What was there is gone by now, so nothing of it can be seen.
    SideEffect(Curtain::open)
    if (state.open) kept.SaveableStateProvider("ferry", content) else LockScreen(ferry, state)
}

@Composable
private fun LockScreen(
    ferry: Ferry,
    state: LockState,
) = Box(Modifier.fillMaxSize().safeDrawingPadding().testTag("lock"), Alignment.Center) {
    // Before the lock is decided there is the mark and nothing else.
    if (!state.locked) return@Box Mark(88.dp)
    // Not tied to this screen: the phone's own question may take its place for a while.
    LifecycleStartEffect(Unit) {
        ferry.launch { ferry.lock.unlock() }
        onStopOrDispose {}
    }
    if (state.pin) {
        PinLock(ferry, state)
    } else {
        Column(Modifier.padding(32.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
            Heading(ferry, state)
            Button(
                { ferry.launch { ferry.lock.unlock() } },
                Modifier.testTag("lock-unlock"),
                enabled = !state.asking,
            ) { Text(stringResource(R.string.vault_unlock)) }
            if (state.problem == LockProblem.NoPasscode) {
                TextButton({ ferry.launch { ferry.lock.giveUp() } }) { Text(stringResource(R.string.lock_give_up)) }
            }
        }
    }
}

@Composable
private fun PinLock(
    ferry: Ferry,
    state: LockState,
) = BoxWithConstraints(Modifier.fillMaxSize(), Alignment.Center) {
    // In memory only: a saved state would leave the app with the PIN in it.
    var digits by remember { mutableStateOf("") }
    var wrong by rememberSaveable { mutableIntStateOf(0) }
    val pad: @Composable () -> Unit = {
        PinPad(
            digits,
            { digits = it },
            stringResource(R.string.vault_unlock),
            enabled = state.waitUntil == null && !state.asking,
            onDone = {
                val typed = digits
                digits = ""
                ferry.launch {
                    ferry.lock.enter(typed)
                    if (ferry.lock.state.value.problem is LockProblem.WrongPin) wrong += 1
                }
            },
            wrong = wrong,
            corner =
                if (!state.offersBiometrics) {
                    null
                } else {
                    {
                        IconButton({ ferry.launch { ferry.lock.unlock() } }, Modifier.testTag("lock-finger")) {
                            Symbol(R.drawable.ic_fingerprint, description = stringResource(R.string.lock_with_finger))
                        }
                    }
                },
        )
    }
    if (maxHeight < TALL && maxWidth > maxHeight) {
        Row(
            Modifier.verticalScroll(rememberScrollState()).padding(16.dp),
            Arrangement.spacedBy(40.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.widthIn(max = 280.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
                Heading(ferry, state)
            }
            pad()
        }
    } else {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(24.dp).widthIn(max = 420.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterHorizontally,
        ) {
            Heading(ferry, state)
            pad()
        }
    }
}

private val TALL = 600.dp

@Composable
private fun Heading(
    ferry: Ferry,
    state: LockState,
) {
    Mark(if (state.pin) 56.dp else 88.dp)
    Text(
        stringResource(R.string.lock_title),
        Modifier.semantics { heading() },
        style = MaterialTheme.typography.headlineSmall,
    )
    val until = state.waitUntil
    if (state.pin && until != null) return PinWait(until) { ferry.launch { ferry.lock.waited() } }
    LockWords(
        when (val problem = state.problem) {
            LockProblem.Refused -> {
                stringResource(R.string.lock_refused)
            }

            LockProblem.NoPasscode -> {
                stringResource(R.string.lock_no_passcode)
            }

            LockProblem.PinMissing -> {
                stringResource(R.string.lock_pin_missing)
            }

            is LockProblem.WrongPin -> {
                wrongPin(problem.left)
            }

            null -> {
                stringResource(
                    when {
                        !state.pin -> R.string.lock_vaults
                        state.changed -> R.string.lock_changed
                        else -> R.string.pin_enter
                    },
                )
            }
        },
    )
}

/** Ferry's mark, as on the home screen. */
@Composable
internal fun Mark(side: Dp) =
    Surface(Modifier.size(side), RoundedCornerShape(side / 4), colorResource(R.color.launcher_background)) {
        // The artwork has the margin that a launcher cuts away.
        Image(painterResource(R.drawable.ic_launcher_foreground), null, Modifier.requiredSize(side * 1.5f))
    }
