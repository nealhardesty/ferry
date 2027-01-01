package com.roadwaffle.ferry.ui.viewers.pdf.words

import android.os.SystemClock
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Who speaks: the phone's own voices, or a stand-in in a test. Called on the main thread, and answers there. */
internal interface Voice {
    /** Whether the phone has anything that speaks. */
    val isInstalled: Boolean

    /** False when it does not start. */
    suspend fun begin(): Boolean

    /**
     * The person's own voice for a language, and their usual one for null. False when there is none that speaks without
     * the network: nothing of a document leaves the phone.
     */
    fun choose(language: String?): Boolean

    /** [onEnd] is told whether all of it was said. Not called for what was cut off. */
    fun say(
        words: String,
        percent: Int,
        onEnd: (Boolean) -> Unit,
    )

    fun hush()

    fun end()
}

/** The phone round the voice: whose turn the sound is, the buttons of the lock screen, and staying awake. */
internal interface Stage {
    /** False when the sound is not to be had now: during a call. */
    fun enter(speech: PdfSpeech): Boolean

    /** [yields]: other apps may have the sound. Not when it was only taken for a moment, and will come back. */
    fun pause(
        speech: PdfSpeech,
        yields: Boolean,
    )

    fun leave(speech: PdfSpeech)

    fun tellAnew()
}

/** When reading aloud ends by itself. */
internal sealed interface SleepTimer {
    data object Off : SleepTimer

    data class Minutes(
        val minutes: Int,
    ) : SleepTimer

    data object Chapter : SleepTimer
}

internal sealed interface SpeechTrouble {
    data object NothingToRead : SpeechTrouble

    data object NoEngine : SpeechTrouble

    data class NoVoice(
        val language: String,
    ) : SpeechTrouble

    data object Failed : SpeechTrouble
}

/**
 * Reads a document aloud, sentence by sentence (SPEC §22.10). The sound is held only while something is spoken: nothing
 * silent is ever played to stay alive.
 */
@Stable
internal class PdfSpeech(
    private val scope: CoroutineScope,
    private val voice: Voice,
    private val stage: Stage,
    private val text: suspend (Int) -> PageText?,
    private val count: () -> Int,
    private val percent: () -> Int,
    /** What the lock screen may say. Null for "Ferry" and nothing more. */
    val title: () -> String? = { null },
    private val chapterEnd: (Int) -> Int? = { null },
    private val now: () -> Long = SystemClock::elapsedRealtime,
) {
    enum class State { OFF, SPEAKING, PAUSED }

    private enum class Which { FIRST, LAST }

    private class Goal(
        val page: Int,
        val which: Which = Which.FIRST,
        /** The letter of the page's text to begin at. */
        val from: Int? = null,
    )

    var state by mutableStateOf(State.OFF)
        private set
    var sentence by mutableStateOf<Sentence?>(null)
        private set
    var timer by mutableStateOf<SleepTimer>(SleepTimer.Off)
        private set
    var trouble by mutableStateOf<SpeechTrouble?>(null)
        private set

    private var sentences = emptyList<Sentence>()
    private var at = 0
    private var going: Job? = null

    /** Where it is on its way to: paused before it got there, it goes there when it goes on. */
    private var goal: Goal? = null
    private var saying = 0
    private var wasInterrupted = false
    private var endsAt: Long? = null
    private var endPage: Int? = null
    private var hasBegun = false
    private var language: String? = null
    private var anyVoice = false

    fun start(
        page: Int,
        from: Int? = null,
    ) {
        language = null
        trouble = null
        anyVoice = false
        state = State.SPEAKING
        if (!stage.enter(this)) state = State.PAUSED
        go(Goal(page, from = from))
    }

    fun toggle() = if (state == State.SPEAKING) pause() else resume()

    fun pause() = pause(yields = true)

    private fun pause(yields: Boolean) {
        wasInterrupted = false
        if (state != State.SPEAKING) return
        state = State.PAUSED
        silence()
        stage.pause(this, yields)
    }

    /** From the beginning of the sentence it was in. */
    fun resume() {
        if (state != State.PAUSED) return
        wasInterrupted = false
        trouble = null
        // A call still has the sound: later, by hand.
        if (!stage.enter(this)) return
        state = State.SPEAKING
        goal?.let(::go) ?: say()
    }

    fun stop() {
        if (state == State.OFF) return
        state = State.OFF
        going?.cancel()
        silence()
        voice.end()
        hasBegun = false
        sentences = emptyList()
        goal = null
        sentence = null
        timer = SleepTimer.Off
        endsAt = null
        endPage = null
        stage.leave(this)
    }

    /** A sentence on or back, over the end of the page too. */
    fun skip(by: Int) {
        if (state == State.OFF) return
        val next = at + by
        if (goal == null && next in sentences.indices) {
            at = next
            again()
            return
        }
        val page = goal?.page ?: sentences.firstOrNull()?.page ?: return
        if (page + by in
            0 until count()
        ) {
            go(Goal(page + by, if (by > 0) Which.FIRST else Which.LAST))
        } else if (by < 0) {
            again()
        }
    }

    /** The speed was chosen anew: the sentence begins again with it. */
    fun hasNewSpeed() {
        if (state == State.SPEAKING && goal == null) again()
    }

    fun sleepAfter(timer: SleepTimer) {
        this.timer = timer
        endsAt = (timer as? SleepTimer.Minutes)?.let { now() + it.minutes * MINUTE_MS }
        endPage = if (timer == SleepTimer.Chapter) sentence?.page?.let(chapterEnd) ?: (count() - 1) else null
    }

    /** There is no voice for the language of the page, and the person wants to hear it in their own all the same. */
    fun readAnyway() {
        anyVoice = true
        resume()
    }

    fun dismissTrouble() {
        val before = trouble
        trouble = null
        // Nothing was said yet, and nothing can be: its buttons would stand there for nothing.
        if (before != null && sentence == null) stop()
    }

    /** What the lock screen may say has changed. */
    fun tellAnew() = stage.tellAnew()

    /** Another app, an alarm or a call has the sound for a moment. */
    fun interrupted() {
        if (state != State.SPEAKING) return
        pause(yields = false)
        wasInterrupted = true
    }

    fun mayGoOn() {
        if (wasInterrupted) resume()
    }

    /** The page after this one, and the next, until one has something to say. */
    private fun go(to: Goal) {
        going?.cancel()
        silence()
        goal = to
        going =
            scope.launch {
                var page = to.page
                while (page in 0 until count()) {
                    val found = text(page)
                    val said = found?.sentences(page).orEmpty()
                    if (said.isNotEmpty()) {
                        val from = to.from?.takeIf { page == to.page }
                        arrive(said, if (to.which == Which.LAST) said.lastIndex else first(found!!, said, from))
                        return@launch
                    }
                    page += if (to.which == Which.LAST) -1 else 1
                }
                goal = null
                when {
                    // Nothing before this page, only a cover perhaps: from its beginning again, and not the end.
                    to.which == Which.LAST && sentences.isNotEmpty() -> again()

                    sentence == null -> fail(SpeechTrouble.NothingToRead)

                    else -> stop()
                }
            }
    }

    private fun first(
        page: PageText,
        said: List<Sentence>,
        from: Int?,
    ): Int {
        if (from == null) return 0
        return said
            .indexOfFirst { one -> page.blocks[one.block].onPage(one.range).any { it.last >= from } }
            .coerceAtLeast(0)
    }

    private suspend fun arrive(
        said: List<Sentence>,
        index: Int,
    ) {
        if (!hasBegun) {
            if (!voice.begin()) {
                return fail(if (voice.isInstalled) SpeechTrouble.Failed else SpeechTrouble.NoEngine)
            }
            hasBegun = true
        }
        val told = Language.of(said.joinToString(" ") { it.text })
        if (told != null && told != language) {
            val isThere = voice.choose(told)
            // Later in the document it goes on in the voice it has.
            if (!isThere && language == null && !anyVoice) return fail(SpeechTrouble.NoVoice(told))
            if (!isThere && anyVoice && !voice.choose(null)) return fail(SpeechTrouble.NoEngine)
            language = told
        } else if (told == null && language == null && !voice.choose(null)) {
            return fail(SpeechTrouble.NoEngine)
        }
        sentences = said
        at = index
        goal = null
        if (state == State.SPEAKING) say() else sentence = sentences[at]
    }

    private fun fail(why: SpeechTrouble) {
        if (state == State.SPEAKING) pause(yields = true)
        trouble = why
    }

    private fun again() {
        going?.cancel()
        goal = null
        silence()
        if (state == State.SPEAKING) say() else sentence = sentences.getOrNull(at)
    }

    private fun say() {
        val one = sentences.getOrNull(at) ?: return
        sentence = one
        val number = ++saying
        voice.say(one.text, percent()) { wasSaid -> if (number == saying && state == State.SPEAKING) ended(wasSaid) }
    }

    private fun ended(wasSaid: Boolean) {
        val page = sentences[at].page
        when {
            !wasSaid -> fail(SpeechTrouble.Failed)
            endsAt?.let { now() >= it } == true -> stop()
            at < sentences.lastIndex -> again(at + 1)
            endPage?.let { page >= it } == true -> stop()
            else -> go(Goal(page + 1))
        }
    }

    private fun again(index: Int) {
        at = index
        say()
    }

    private fun silence() {
        saying++
        voice.hush()
    }

    private companion object {
        const val MINUTE_MS = 60_000L
    }
}
