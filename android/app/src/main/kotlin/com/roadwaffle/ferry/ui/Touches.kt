package com.roadwaffle.ferry.ui

import android.accessibilityservice.AccessibilityServiceInfo
import android.content.Context
import android.view.HapticFeedbackConstants
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalRippleThemeConfiguration
import androidx.compose.material3.RippleDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Visibility
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Decorated
import com.roadwaffle.ferry.ui.transfers.title
import com.roadwaffle.ferry.ui.wide.Ending
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferState

/** What the whole of Ferry has in common: what moves, how the focus is seen, and what is felt and said. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Touches(
    ferry: Ferry,
    content: @Composable () -> Unit,
) = Decorated(ferry) {
    // A ring around what the keyboard is on: a shade alone cannot be found again from across a desk.
    CompositionLocalProvider(
        LocalRippleThemeConfiguration provides RippleDefaults.InsetFocusRingThemeConfiguration,
        content = content,
    )
    Endings(ferry)
}

/** What is felt and said of one that has ended. */
internal enum class Felt(
    val constant: Int,
) {
    WELL(HapticFeedbackConstants.CONFIRM),
    BADLY(HapticFeedbackConstants.REJECT),
    ;

    companion object {
        /** `null` for what was stopped by hand, or has to wait: that is nobody's news. */
        fun of(result: RunResult): Felt? =
            when (result) {
                RunResult.DONE -> WELL
                RunResult.FAILED, RunResult.DONE_WITH_ISSUES, RunResult.STOPPED_BY_GUARD -> BADLY
                RunResult.WAITING -> null
            }

        fun of(state: TransferState): Felt? =
            when (state) {
                TransferState.DONE -> WELL
                TransferState.FAILED -> BADLY
                else -> null
            }
    }
}

/**
 * Which runs that ended are news. What was asked for always is. A sync that tries again by itself and fails as it
 * did before is not: it would buzz every few seconds until somebody mends it, and its row says it all along.
 */
internal class RunNews {
    private val byHand = mutableSetOf<Long>()
    private val before = mutableMapOf<Long, RunResult>()

    fun began(
        sync: Long,
        trigger: RunTrigger,
    ) {
        if (trigger == RunTrigger.MANUAL) byHand += sync else byHand -= sync
    }

    fun ended(
        sync: Long,
        result: RunResult,
    ): Boolean {
        val again = before.put(sync, result) == result && result != RunResult.DONE
        return byHand.remove(sync) || !again
    }
}

/** What changed between two looks at the transfers. */
internal class TransferNews(
    val begun: List<TransferRecord>,
    val ended: List<TransferRecord>,
) {
    companion object {
        private val OVER = setOf(TransferState.DONE, TransferState.FAILED, TransferState.CANCELLED)

        /** One that is new and over already was too short to be heard beginning. */
        fun of(
            before: List<TransferRecord>,
            now: List<TransferRecord>,
        ): TransferNews {
            val known = before.associateBy { it.id }
            return TransferNews(
                begun = now.filter { it.id !in known && it.state !in OVER },
                ended = now.filter { it.state in OVER && known[it.id]?.let { old -> old.state !in OVER } ?: true },
            )
        }
    }
}

/**
 * Hears runs and transfers begin and end, in one place and not in each strip: a short touch at the end, which
 * Android leaves out where the person has switched touches off, and for a screen reader one sentence when there is
 * quiet (SPEC §22.7). One that is over at once is said only when it is.
 */
@Composable
internal fun Endings(ferry: Ferry) {
    val view = LocalView.current
    val context = LocalContext.current
    val resources = LocalResources.current
    val said = remember { Channel<String>(Channel.UNLIMITED) }
    var words by remember { mutableStateOf("") }

    fun feel(felt: Felt?) {
        if (felt != null && Visibility.isVisible) view.performHapticFeedback(felt.constant)
    }

    fun say(text: String) {
        if (Visibility.isVisible && isSpoken(context)) said.trySend(text)
    }

    LaunchedEffect(ferry) {
        val begins = mutableMapOf<Long, Job>()
        val runs = RunNews()
        ferry.events.collect { event ->
            when (event) {
                is Event.SyncRunStarted -> {
                    runs.began(event.syncId, event.trigger)
                    begins.remove(event.syncId)?.cancel()
                    begins[event.syncId] =
                        launch {
                            delay(SHORT_MS)
                            name(ferry, event.syncId)?.let { say(resources.getString(R.string.strip_syncing, it)) }
                        }
                }

                is Event.SyncRunFinished -> {
                    begins.remove(event.syncId)?.cancel()
                    if (!runs.ended(event.syncId, event.result)) return@collect
                    feel(Felt.of(event.result))
                    quietly {
                        val sync = ferry.core.syncs().firstOrNull { it.sync.id == event.syncId } ?: return@quietly
                        val name = sync.sync.settings.name
                        val ending = Ending.of(event.syncId, name, event.result, event.counts, sync.lastRun)
                        say(ending?.words(context) ?: resources.getString(R.string.strip_needs, name))
                    }
                }

                else -> {}
            }
        }
    }
    LaunchedEffect(ferry) {
        val begins = mutableMapOf<Long, Job>()
        var before: List<TransferRecord>? = null
        ferry.transfers.state.collect { state ->
            val news = before?.let { TransferNews.of(it, state.jobs) }
            // The first look is at what was there already, which is no news.
            before = state.jobs
            news?.begun?.forEach { job ->
                begins[job.id] =
                    launch {
                        delay(SHORT_MS)
                        say(job.title(context))
                    }
            }
            news?.ended?.forEach { job ->
                begins.remove(job.id)?.cancel()
                feel(Felt.of(job.state))
                say(job.ending(context))
            }
        }
    }
    LaunchedEffect(Unit) {
        for (next in said) {
            words = next
            delay(HEARD_MS)
            // Nothing is left to be found by a finger, and the same words said again are a change again.
            words = ""
            delay(QUIET_MS)
        }
    }
    // In a box of its own: a Surface makes what is in it as large as itself, and over everything else this would be
    // all that a screen reader finds.
    Box {
        Box(
            Modifier.size(1.dp).semantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = words
            },
        )
    }
}

private const val SHORT_MS = 700L
private const val HEARD_MS = 2000L
private const val QUIET_MS = 100L

private fun name(
    ferry: Ferry,
    syncId: Long,
): String? =
    ferry.syncs.state.value
        .sync(syncId)
        ?.sync
        ?.settings
        ?.name

private fun TransferRecord.ending(context: Context): String =
    when (state) {
        TransferState.FAILED -> context.getString(R.string.spoken_transfer_failed, title(context))
        TransferState.CANCELLED -> context.getString(R.string.spoken_transfer_stopped, title(context))
        else -> title(context)
    }

/** Whether something reads the screen aloud: only then is there anybody to say it to. */
private fun isSpoken(context: Context): Boolean =
    context
        .getSystemService(AccessibilityManager::class.java)
        .let {
            it.isEnabled &&
                it.getEnabledAccessibilityServiceList(AccessibilityServiceInfo.FEEDBACK_SPOKEN).isNotEmpty()
        }
