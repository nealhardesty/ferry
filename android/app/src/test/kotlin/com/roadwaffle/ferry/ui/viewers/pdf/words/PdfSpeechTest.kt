package com.roadwaffle.ferry.ui.viewers.pdf.words

import com.roadwaffle.ferry.ui.viewers.pdf.words.PdfSpeech.State
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PdfSpeechTest {
    /** Says nothing, and is told when a sentence has ended. */
    private class SilentVoice(
        private val languages: Set<String?> = setOf(null, "en"),
        override val isInstalled: Boolean = true,
        var begins: Boolean = isInstalled,
    ) : Voice {
        val said = mutableListOf<String>()
        val chosen = mutableListOf<String?>()
        var hasEnded = false
        private var onEnd: ((Boolean) -> Unit)? = null

        override suspend fun begin() = begins

        override fun choose(language: String?) = (language in languages).also { if (it) chosen += language }

        override fun say(
            words: String,
            percent: Int,
            onEnd: (Boolean) -> Unit,
        ) {
            said += words
            this.onEnd = onEnd
        }

        fun finish(wasSaid: Boolean = true) = onEnd!!(wasSaid)

        override fun hush() = Unit

        override fun end() {
            hasEnded = true
        }
    }

    private class QuietStage : Stage {
        var on: PdfSpeech? = null
        var isBusy = false
        var held = false

        override fun enter(speech: PdfSpeech): Boolean {
            if (isBusy) return false
            on = speech
            held = true
            return true
        }

        override fun pause(
            speech: PdfSpeech,
            yields: Boolean,
        ) {
            if (yields) held = false
        }

        override fun leave(speech: PdfSpeech) {
            on = null
            held = false
        }

        override fun tellAnew() = Unit
    }

    private val voice = SilentVoice()
    private val stage = QuietStage()
    private var clock = 0L

    private fun page(vararg lines: String) = Printed().lines(*lines).read()

    private val book =
        listOf(
            page("One is the first of them. Two is", "the next one here."),
            Printed().read(),
            page("Three is on another page. Four", "ends the book."),
        )

    private fun TestScope.speech(
        pages: List<PageText> = book,
        voice: Voice = this@PdfSpeechTest.voice,
        chapterEnd: (Int) -> Int? = { null },
    ) = PdfSpeech(
        TestScope(UnconfinedTestDispatcher(testScheduler)),
        voice,
        stage,
        text = { pages[it] },
        count = { pages.size },
        percent = { 100 },
        chapterEnd = chapterEnd,
        now = { clock },
    )

    @Test
    fun `it reads sentence by sentence, over a page without words, to the end`() =
        runTest {
            val speech = speech()
            speech.start(0)
            repeat(3) { voice.finish() }
            assertEquals(2, speech.sentence?.page)
            assertTrue(stage.held)
            voice.finish()
            assertEquals(
                listOf(
                    "One is the first of them.",
                    "Two is the next one here.",
                    "Three is on another page.",
                    "Four ends the book.",
                ),
                voice.said,
            )
            assertEquals(State.OFF, speech.state)
            assertNull(speech.sentence)
            assertTrue(voice.hasEnded && !stage.held)
        }

    @Test
    fun `it begins with the sentence of the word that was chosen`() =
        runTest {
            val speech = speech()
            speech.start(0, book[0].text.indexOf("next"))
            assertEquals("Two is the next one here.", voice.said.single())
        }

    @Test
    fun `back and on go over the end of a page, and back from the first sentence says it again`() =
        runTest {
            val speech = speech()
            speech.start(0)
            speech.skip(-1)
            assertEquals("One is the first of them.", voice.said.last())
            speech.skip(1)
            speech.skip(1)
            assertEquals("Three is on another page.", voice.said.last())
            speech.skip(-1)
            assertEquals("Two is the next one here.", voice.said.last())
        }

    @Test
    fun `paused it gives the sound back, and goes on from the beginning of the sentence`() =
        runTest {
            val speech = speech()
            speech.start(0)
            val late = voice
            speech.pause()
            assertEquals(State.PAUSED, speech.state)
            assertTrue(!stage.held)
            // The sentence that was cut off says that it ended, and nothing comes of it.
            late.finish()
            assertEquals(1, voice.said.size)
            speech.skip(1)
            assertEquals(1, voice.said.size)
            speech.resume()
            assertEquals("Two is the next one here.", voice.said.last())
        }

    @Test
    fun `after a call it goes on by itself, and not when it was paused by hand`() =
        runTest {
            val speech = speech()
            speech.start(0)
            speech.interrupted()
            assertEquals(State.PAUSED, speech.state)
            assertTrue(stage.held)
            speech.mayGoOn()
            assertEquals(State.SPEAKING, speech.state)
            speech.interrupted()
            speech.pause()
            speech.mayGoOn()
            assertEquals(State.PAUSED, speech.state)
        }

    @Test
    fun `during a call it waits, with its buttons there`() =
        runTest {
            stage.isBusy = true
            val speech = speech()
            speech.start(0)
            assertEquals(State.PAUSED, speech.state)
            assertEquals("One is the first of them.", speech.sentence?.text)
            assertTrue(voice.said.isEmpty())
            stage.isBusy = false
            speech.resume()
            assertEquals(1, voice.said.size)
        }

    @Test
    fun `the sleep timer ends it at the end of a sentence, or of the chapter`() =
        runTest {
            val speech = speech()
            speech.start(0)
            speech.sleepAfter(SleepTimer.Minutes(10))
            clock = 599_000
            voice.finish()
            clock = 600_000
            assertEquals(State.SPEAKING, speech.state)
            voice.finish()
            assertEquals(State.OFF, speech.state)
            assertEquals(SleepTimer.Off, speech.timer)

            val other = speech(chapterEnd = { 0 })
            other.start(0)
            other.sleepAfter(SleepTimer.Chapter)
            voice.finish()
            assertEquals(State.SPEAKING, other.state)
            voice.finish()
            assertEquals(State.OFF, other.state)
        }

    @Test
    fun `where there is nothing to read, no engine or no voice, it says so`() =
        runTest {
            val empty = speech(pages = listOf(Printed().read()))
            empty.start(0)
            assertEquals(SpeechTrouble.NothingToRead, empty.trouble)
            empty.dismissTrouble()
            assertEquals(State.OFF, empty.state)

            val mute = speech(voice = SilentVoice(isInstalled = false))
            mute.start(0)
            assertEquals(SpeechTrouble.NoEngine, mute.trouble)

            val german = listOf(page("Der Hafen war an dem Morgen still,", "und es ist nicht bekannt, wer das war."))
            val foreign = speech(pages = german)
            foreign.start(0)
            assertEquals(SpeechTrouble.NoVoice("de"), foreign.trouble)
            assertTrue(voice.said.isEmpty())
            foreign.readAnyway()
            assertEquals(1, voice.said.size)
            assertEquals(listOf<String?>(null), voice.chosen)
        }

    @Test
    fun `an engine that does not start is not called missing, and can be tried again`() =
        runTest {
            val slow = SilentVoice(begins = false)
            val speech = speech(voice = slow)
            speech.start(0)
            assertEquals(SpeechTrouble.Failed, speech.trouble)
            slow.begins = true
            speech.resume()
            assertEquals(State.SPEAKING, speech.state)
            assertEquals("One is the first of them.", slow.said.single())
        }

    @Test
    fun `a voice that fails pauses, and can be tried again`() =
        runTest {
            val speech = speech()
            speech.start(0)
            voice.finish(wasSaid = false)
            assertEquals(SpeechTrouble.Failed, speech.trouble)
            assertEquals(State.PAUSED, speech.state)
            speech.resume()
            assertNull(speech.trouble)
            assertEquals(listOf("One is the first of them.", "One is the first of them."), voice.said)
        }
}
