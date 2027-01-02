package com.roadwaffle.ferry.ui.viewers.pdf.words

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.common.switched
import java.text.NumberFormat
import java.util.Locale

/** The buttons of Read Aloud, at the foot while it is on (SPEC §22.10). */
@Composable
internal fun SpeechBar(
    speech: PdfSpeech,
    ferry: Ferry,
    /** Whether the document has chapters to stop at the end of. */
    hasChapters: Boolean,
    modifier: Modifier = Modifier,
) = Surface(
    modifier.testTag("pdf-speech"),
    shape = MaterialTheme.shapes.extraLarge,
    color = MaterialTheme.colorScheme.surfaceContainerHigh,
    contentColor = MaterialTheme.colorScheme.onSurface,
    shadowElevation = 2.dp,
) {
    // With the largest text a second row, and no button off the edge.
    FlowRow(
        Modifier.padding(horizontal = 6.dp),
        horizontalArrangement = Arrangement.Center,
        itemVerticalAlignment = Alignment.CenterVertically,
    ) {
        SpeedButton(speech, ferry)
        SymbolButton(R.drawable.ic_skip_previous, R.string.speech_previous) { speech.skip(-1) }
        if (speech.state == PdfSpeech.State.SPEAKING) {
            SymbolButton(R.drawable.ic_pause, R.string.speech_pause) { speech.pause() }
        } else {
            SymbolButton(R.drawable.ic_play, R.string.speech_go_on) { speech.resume() }
        }
        SymbolButton(R.drawable.ic_skip_next, R.string.speech_next) { speech.skip(1) }
        TimerButton(speech, hasChapters)
        SymbolButton(R.drawable.ic_close, R.string.speech_stop) { speech.stop() }
    }
}

/** "1.25×", as the person's language writes it. */
private fun speedWords(percent: Int): String = NumberFormat.getInstance().format(percent / 100.0) + "×"

@Composable
private fun SpeedButton(
    speech: PdfSpeech,
    ferry: Ferry,
) = Box {
    var opens by remember { mutableStateOf(false) }
    val words = stringResource(R.string.speech_speed)
    TextButton(
        { opens = true },
        Modifier.semantics {
            contentDescription = words
            stateDescription = speedWords(WordOptions.speed)
        },
    ) { Text(speedWords(WordOptions.speed), color = MaterialTheme.colorScheme.onSurface) }
    DropdownMenu(opens, { opens = false }) {
        for (one in WordOptions.speeds) {
            Choice(speedWords(one), one == WordOptions.speed) {
                opens = false
                WordOptions.chooseSpeed(ferry, one)
                speech.hasNewSpeed()
            }
        }
    }
}

@Composable
private fun TimerButton(
    speech: PdfSpeech,
    hasChapters: Boolean,
) = Box {
    var opens by remember { mutableStateOf(false) }
    val choices =
        buildList {
            add(SleepTimer.Off)
            for (minutes in listOf(10, 20, 30, 60)) add(SleepTimer.Minutes(minutes))
            if (hasChapters) add(SleepTimer.Chapter)
        }
    val now = speech.timer.words()
    Box(Modifier.semantics { stateDescription = now }) {
        SymbolButton(
            if (speech.timer == SleepTimer.Off) R.drawable.ic_bedtime else R.drawable.ic_bedtime_filled,
            R.string.speech_timer,
        ) { opens = true }
    }
    DropdownMenu(opens, { opens = false }) {
        for (one in choices) {
            Choice(one.words(), one == speech.timer) {
                opens = false
                speech.sleepAfter(one)
            }
        }
    }
}

@Composable
private fun SleepTimer.words() =
    when (this) {
        SleepTimer.Off -> stringResource(R.string.speech_timer_off)
        is SleepTimer.Minutes -> stringResource(R.string.speech_timer_minutes, minutes)
        SleepTimer.Chapter -> stringResource(R.string.speech_timer_chapter)
    }

@Composable
private fun Choice(
    words: String,
    on: Boolean,
    onChoose: () -> Unit,
) = DropdownMenuItem(
    { Text(words) },
    onChoose,
    Modifier.semantics { selected = on },
    leadingIcon = { if (on) Symbol(R.drawable.ic_check) },
)

/** Why nothing is read, and what can be done about it. */
@Composable
internal fun SpeechTroubles(speech: PdfSpeech) {
    val context = LocalContext.current
    val settings: @Composable () -> Unit = {
        TextButton({
            speech.dismissTrouble()
            context.openVoices()
        }) { Text(stringResource(R.string.speech_settings)) }
    }
    val close: @Composable (Int) -> Unit = { TextButton(speech::dismissTrouble) { Text(stringResource(it)) } }
    when (val trouble = speech.trouble) {
        null -> {}

        SpeechTrouble.NothingToRead -> {
            Trouble(speech, stringResource(R.string.speech_nothing), stringResource(R.string.speech_nothing_note), {
                close(R.string.ok)
            })
        }

        SpeechTrouble.NoEngine -> {
            Trouble(
                speech,
                stringResource(R.string.speech_no_engine),
                stringResource(R.string.speech_no_engine_note),
                settings,
            ) { close(R.string.cancel) }
        }

        SpeechTrouble.Failed -> {
            Trouble(speech, stringResource(R.string.speech_failed), stringResource(R.string.speech_failed_note), {
                TextButton(speech::resume) { Text(stringResource(R.string.speech_go_on)) }
            }) {
                close(R.string.cancel)
                settings()
            }
        }

        is SpeechTrouble.NoVoice -> {
            val own = LocalConfiguration.current.locales[0]
            val language = Locale.forLanguageTag(trouble.language).getDisplayLanguage(own)
            Trouble(
                speech,
                stringResource(R.string.speech_no_voice, language),
                stringResource(R.string.speech_no_voice_note, language),
                settings,
            ) {
                close(R.string.cancel)
                TextButton(speech::readAnyway) { Text(stringResource(R.string.speech_anyway)) }
            }
        }
    }
}

@Composable
private fun Trouble(
    speech: PdfSpeech,
    title: String,
    note: String,
    confirm: @Composable () -> Unit,
    dismiss: @Composable () -> Unit = {},
) = AlertDialog(
    onDismissRequest = speech::dismissTrouble,
    confirmButton = confirm,
    dismissButton = dismiss,
    title = { Text(title) },
    text = { Text(note) },
)

/** Where the system keeps its voices. The screen has no name that Android promises. */
private fun Context.openVoices() {
    for (action in listOf(
        "com.android.settings.TTS_SETTINGS",
        Settings.ACTION_ACCESSIBILITY_SETTINGS,
        Settings.ACTION_SETTINGS,
    )) {
        if (runCatching { startActivity(Intent(action).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess) return
    }
}

/** For Reading Options: whether the document is shown as text, and how large the words are. */
@Composable
internal fun TextOptions(
    ferry: Ferry,
    isAsText: Boolean,
    onAsText: (Boolean) -> Unit,
) {
    Row(
        title = stringResource(R.string.pdf_as_text),
        icon = R.drawable.ic_description,
        detail = if (isAsText) stringResource(R.string.pdf_as_text_note) else null,
        modifier = Modifier.switched(isAsText),
        onClick = { onAsText(!isAsText) },
        trailing = { Switch(isAsText, null, Modifier.testTag("pdf-as-text")) },
    )
    if (isAsText) TextSize(ferry)
}

@Composable
private fun TextSize(ferry: Ferry) {
    val size = WordOptions.textSize
    Row(
        title = stringResource(R.string.pdf_text_size),
        icon = R.drawable.ic_description,
        leading = { Spacer(Modifier.size(24.dp)) },
        detail = stringResource(R.string.pdf_text_percent, size),
        trailing = {
            Row {
                TextSizeButton(R.string.pdf_text_smaller, "−", size > WordOptions.textSizes.first) {
                    WordOptions.chooseTextSize(ferry, size - STEP)
                }
                TextSizeButton(R.string.pdf_text_larger, "+", size < WordOptions.textSizes.last) {
                    WordOptions.chooseTextSize(ferry, size + STEP)
                }
            }
        },
    )
}

@Composable
private fun TextSizeButton(
    @StringRes words: Int,
    sign: String,
    enabled: Boolean,
    onPress: () -> Unit,
) {
    val said = stringResource(words)
    TextButton(onPress, Modifier.semantics { contentDescription = said }, enabled) {
        Text(sign, style = MaterialTheme.typography.titleLarge)
    }
}

private const val STEP = 10
