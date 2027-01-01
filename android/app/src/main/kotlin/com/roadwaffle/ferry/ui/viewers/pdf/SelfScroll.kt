package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.SymbolButton

/**
 * A continuous document that scrolls by itself, for hands that hold an instrument or a cup (SPEC §22.10). A finger on
 * the page holds it still for as long as it is there.
 */
@Stable
internal class SelfScroll {
    var isOn by mutableStateOf(false)
        private set
    var isPaused by mutableStateOf(false)
        private set

    /** A finger is on the page. */
    var isHeld = false

    fun start() {
        isOn = true
        isPaused = false
    }

    fun pause(on: Boolean) {
        isPaused = on
    }

    fun stop() {
        isOn = false
        isPaused = false
    }

    /** Moves the list on, frame by frame, until this is cancelled or the end is reached, where it pauses. */
    suspend fun run(
        list: LazyListState,
        speed: () -> Int,
        /** It is being read, though nobody touches it. */
        onUsed: () -> Unit,
    ) {
        var last = 0L
        while (isOn && !isPaused) {
            withFrameNanos { now ->
                if (last > 0 && !isHeld && !list.isScrollInProgress) {
                    val height = list.layoutInfo.viewportSize.height
                    list.dispatchRawDelta(step(speed(), height, (now - last) / NANOS))
                }
                last = now
            }
            onUsed()
            if (!list.canScrollForward && !isHeld) pause(true)
        }
    }

    companion object {
        private const val NANOS = 1_000_000_000f
        private const val LONGEST = 0.1f

        /** How far to go in a moment: [speed] is in thousandths of the height a second. */
        fun step(
            speed: Int,
            height: Int,
            seconds: Float,
        ): Float = speed / 1000f * height * seconds.coerceIn(0f, LONGEST)
    }
}

/** Its few buttons, while it is on. */
@Composable
internal fun SelfScrollBar(reader: PdfReader) {
    val scroll = reader.selfScroll
    Surface(
        Modifier.testTag("pdf-by-itself"),
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 2.dp,
    ) {
        Row(Modifier.padding(horizontal = 4.dp)) {
            SymbolButton(R.drawable.ic_remove, R.string.reading_slower) { reader.options.slower() }
            SymbolButton(
                if (scroll.isPaused) R.drawable.ic_play_arrow else R.drawable.ic_pause,
                if (scroll.isPaused) R.string.reading_on else R.string.reading_pause,
            ) { scroll.pause(!scroll.isPaused) }
            SymbolButton(R.drawable.ic_add, R.string.reading_faster) { reader.options.faster() }
            SymbolButton(R.drawable.ic_close, R.string.reading_stop) { scroll.stop() }
        }
    }
}
