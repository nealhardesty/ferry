package com.roadwaffle.ferry.ui.viewers.pdf

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.roadwaffle.ferry.runtime.quietly
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.ferry_ffi.CoreInterface

/** What holds for every document and in both panes: the core keeps it, and all open readers look at this one. */
@Stable
internal class ReadingOptions(
    private val core: CoreInterface,
    private val scope: CoroutineScope,
) {
    var paper by mutableStateOf(ReadingPaper.WHITE)
        private set

    /** A tap at an edge turns the page. */
    var tapsEdges by mutableStateOf(true)
        private set

    /** Thousandths of the pane's height a second. */
    var scrollSpeed by mutableIntStateOf(30)
        private set

    /** The size of the words in Show as Text, in percent of the system's. */
    var textSize by mutableIntStateOf(100)
        private set

    private val writing = Mutex()

    suspend fun load() {
        quietly { paper = ReadingPaper.of(core.settingText(PAPER)) }
        quietly { tapsEdges = core.settingBool(TAP_EDGES) }
        quietly { scrollSpeed = core.settingInt(SCROLL_SPEED).toInt().coerceIn(SPEEDS) }
        quietly { textSize = core.settingInt(TEXT_SIZE).toInt().coerceIn(TEXT_SIZES) }
    }

    fun choose(wanted: ReadingPaper) {
        paper = wanted
        keep { core.setSettingText(PAPER, paper.key) }
    }

    fun tapEdges(on: Boolean) {
        tapsEdges = on
        keep { core.setSettingBool(TAP_EDGES, tapsEdges) }
    }

    fun slower() = scrollAt(scrollSpeed * 4 / 5)

    fun faster() = scrollAt(scrollSpeed * 5 / 4 + 1)

    private fun scrollAt(speed: Int) {
        scrollSpeed = speed.coerceIn(SPEEDS)
        keep { core.setSettingInt(SCROLL_SPEED, scrollSpeed.toLong()) }
    }

    fun sizeText(percent: Int) {
        textSize = percent.coerceIn(TEXT_SIZES)
        keep { core.setSettingInt(TEXT_SIZE, textSize.toLong()) }
    }

    /** One after the other, and each writes what is chosen by then: the last choice is the one that is kept. */
    private fun keep(write: suspend () -> Unit) {
        scope.launch { writing.withLock { quietly { write() } } }
    }

    companion object {
        private const val PAPER = "reading.paper"
        private const val TAP_EDGES = "reading.tap_edges"
        private const val SCROLL_SPEED = "reading.scroll_speed"
        private const val TEXT_SIZE = "reading.text_size"
        val SPEEDS = 5..200
        val TEXT_SIZES = 60..300
    }
}
