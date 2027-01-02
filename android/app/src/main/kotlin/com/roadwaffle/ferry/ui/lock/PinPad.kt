package com.roadwaffle.ferry.ui.lock

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.keyframes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppLock
import com.roadwaffle.ferry.ui.common.Symbol
import kotlinx.coroutines.delay

/**
 * Ten digits of Ferry's own: no keyboard learns the PIN, and none of it is said aloud or put in a saved state. The
 * digits of a keyboard that is attached work too.
 */
@Composable
internal fun PinPad(
    digits: String,
    onDigits: (String) -> Unit,
    action: String,
    enabled: Boolean,
    onDone: () -> Unit,
    modifier: Modifier = Modifier,
    /** How often it was wrong: the dots shake each time, and the phone with them. */
    wrong: Int = 0,
    corner: (@Composable () -> Unit)? = null,
) {
    val focus = remember { FocusRequester() }
    val ready = enabled && digits.length >= AppLock.SHORTEST

    fun type(digit: Char) {
        if (enabled && digits.length < AppLock.LONGEST) onDigits(digits + digit)
    }

    fun erase() = onDigits(digits.dropLast(1))
    LaunchedEffect(Unit) { focus.requestFocus() }
    Column(
        modifier
            .onPreviewKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                val typed = event.utf16CodePoint.toChar()
                when {
                    typed in '0'..'9' -> type(typed)
                    event.key == Key.Backspace -> erase()
                    event.key == Key.Enter && ready -> onDone()
                    else -> return@onPreviewKeyEvent false
                }
                true
            }.focusRequester(focus)
            .focusable(),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterHorizontally,
    ) {
        Dots(digits.length, Modifier.shaken(wrong))
        for (line in listOf("123", "456", "789")) {
            Row(horizontalArrangement = Arrangement.spacedBy(20.dp)) {
                for (digit in line) DigitKey(digit, enabled, ::type)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(20.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(KEY), Alignment.Center) { corner?.invoke() }
            DigitKey('0', enabled, ::type)
            Surface(
                ::erase,
                Modifier.size(KEY).testTag("pin-erase"),
                digits.isNotEmpty(),
                CircleShape,
                Color.Transparent,
            ) {
                Box(contentAlignment = Alignment.Center) {
                    if (digits.isNotEmpty()) {
                        Symbol(R.drawable.ic_backspace, description = stringResource(R.string.pin_erase))
                    }
                }
            }
        }
        Button(onDone, Modifier.padding(top = 4.dp).testTag("pin-done"), enabled = ready) { Text(action) }
    }
}

private val KEY = 64.dp

@Composable
private fun DigitKey(
    digit: Char,
    enabled: Boolean,
    onType: (Char) -> Unit,
) = Surface(
    { onType(digit) },
    Modifier.size(KEY).testTag("pin-$digit"),
    enabled,
    CircleShape,
    MaterialTheme.colorScheme.surfaceContainerHigh,
) {
    Box(contentAlignment = Alignment.Center) {
        Text(digit.toString(), style = MaterialTheme.typography.headlineSmall)
    }
}

/** A short shake from side to side. Android's own switch for animations stills it; the words say the same. */
@Composable
private fun Modifier.shaken(wrong: Int): Modifier {
    val aside = remember { Animatable(0f) }
    val haptics = LocalHapticFeedback.current
    // Turned or folded, the phone does not shake again for what was wrong before.
    var seen by rememberSaveable { mutableIntStateOf(wrong) }
    LaunchedEffect(wrong) {
        if (wrong <= seen) return@LaunchedEffect
        seen = wrong
        haptics.performHapticFeedback(HapticFeedbackType.Reject)
        aside.snapTo(0f)
        aside.animateTo(
            0f,
            keyframes {
                durationMillis = SHAKE_MS
                for ((at, to) in SHAKES.withIndex()) to at (at + 1) * SHAKE_MS / (SHAKES.size + 1)
            },
        )
    }
    return graphicsLayer { translationX = aside.value.dp.toPx() }
}

private const val SHAKE_MS = 360
private val SHAKES = listOf(-10f, 10f, -7f, 7f, -3f)

/** How many are typed, never which. */
@Composable
private fun Dots(
    count: Int,
    modifier: Modifier,
) {
    val words = LocalResources.current.getQuantityString(R.plurals.pin_typed, count, count)
    Row(
        modifier.padding(vertical = 8.dp).semantics(mergeDescendants = true) {
            contentDescription = words
            liveRegion = LiveRegionMode.Polite
        },
        Arrangement.spacedBy(12.dp),
    ) {
        repeat(maxOf(count, AppLock.SHORTEST)) { at ->
            val full = at < count
            Surface(
                Modifier.size(12.dp),
                CircleShape,
                if (full) MaterialTheme.colorScheme.primary else Color.Transparent,
                border = if (full) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {}
        }
    }
}

/** How long until a PIN may be typed again, counted down. */
@Composable
internal fun PinWait(
    until: Long,
    onOver: () -> Unit,
) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(until) {
        while (true) {
            now = System.currentTimeMillis()
            if (now >= until) break
            delay(TICK)
        }
        onOver()
    }
    val left = ((until - now).coerceAtLeast(0) + SECOND - 1) / SECOND
    LockWords(stringResource(R.string.pin_wait, "%d:%02d".format(left / MINUTE, left % MINUTE)))
}

private const val TICK = 250L
private const val SECOND = 1000L
private const val MINUTE = 60

@Composable
internal fun LockWords(text: String) =
    Text(
        text,
        Modifier.testTag("lock-words"),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
        textAlign = TextAlign.Center,
    )

/** What a wrong PIN is told. */
@Composable
internal fun wrongPin(left: Int?): String =
    if (left == null) {
        stringResource(R.string.pin_wrong)
    } else {
        LocalResources.current.getQuantityString(R.plurals.pin_wrong_left, left, left)
    }
