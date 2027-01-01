package com.roadwaffle.ferry.ui.viewers.pdf.words

import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import java.util.Locale
import kotlin.coroutines.resume
import android.speech.tts.Voice as SystemVoice

/** The voices of the phone, by the engine the person has chosen in the system's settings. */
internal class PhoneVoice(
    private val context: Context,
) : Voice {
    private val main = Handler(Looper.getMainLooper())
    private var speaker: TextToSpeech? = null
    private var number = 0
    private var onEnd: (Boolean) -> Unit = {}

    override val isInstalled
        get() =
            context.packageManager
                .queryIntentServices(
                    Intent(TextToSpeech.Engine.INTENT_ACTION_TTS_SERVICE),
                    0,
                ).isNotEmpty()

    /** An engine that is only just starting says that it failed (SPEC §27, 2027-01-01): it is asked again. */
    override suspend fun begin(): Boolean {
        for (wait in WAITS_MS) {
            delay(wait)
            if (beginsNow()) return true
            if (!isInstalled) return false
        }
        return false
    }

    private suspend fun beginsNow(): Boolean {
        if (speaker != null) return true
        var made: TextToSpeech? = null
        // An engine that never answers must not leave the person waiting.
        val works =
            withTimeoutOrNull(PATIENCE_MS) {
                suspendCancellableCoroutine { told ->
                    made =
                        TextToSpeech(context.applicationContext) { status ->
                            main.post { if (told.isActive) told.resume(status == TextToSpeech.SUCCESS) }
                        }
                }
            } ?: false
        if (!works) {
            made?.shutdown()
            return false
        }
        speaker =
            made?.apply {
                setAudioAttributes(SPOKEN)
                setOnUtteranceProgressListener(listener)
            }
        return speaker != null
    }

    override fun choose(language: String?): Boolean {
        val speaker = speaker ?: return false
        // A broken engine throws where it should say no.
        return runCatching {
            val usual = speaker.defaultVoice
            if (language == null || usual?.locale?.language == Locale.forLanguageTag(language).language) {
                if (usual != null) speaker.voice = usual
            } else {
                // "English" is the English of the person's own list of languages, where that has one.
                val own = context.resources.configuration.locales
                val locale =
                    (0 until own.size()).map { own[it] }.firstOrNull {
                        it.language ==
                            Locale.forLanguageTag(language).language
                    }
                        ?: Locale.forLanguageTag(language)
                if (speaker.setLanguage(locale) < TextToSpeech.LANG_AVAILABLE) return false
            }
            val chosen = speaker.voice ?: return true
            if (chosen.isHere()) return true
            val other =
                speaker.voices
                    .orEmpty()
                    .filter { it.locale.language == chosen.locale.language && it.isHere() }
                    .maxByOrNull(SystemVoice::getQuality) ?: return false
            speaker.setVoice(other) == TextToSpeech.SUCCESS
        }.getOrDefault(false)
    }

    /** Spoken by the phone itself. */
    private fun SystemVoice.isHere() =
        !isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in features.orEmpty()

    override fun say(
        words: String,
        percent: Int,
        onEnd: (Boolean) -> Unit,
    ) {
        this.onEnd = onEnd
        val id = "${++number}"
        speaker?.setSpeechRate(percent / 100f)
        if (speaker?.speak(words, TextToSpeech.QUEUE_FLUSH, null, id) != TextToSpeech.SUCCESS) ended(id, false)
    }

    override fun hush() {
        number++
        speaker?.stop()
    }

    override fun end() {
        hush()
        speaker?.shutdown()
        speaker = null
        onEnd = {}
    }

    private fun ended(
        id: String?,
        wasSaid: Boolean,
    ) = main.post { if (id == "$number") onEnd(wasSaid) }

    private val listener =
        object : UtteranceProgressListener() {
            override fun onStart(id: String?) = Unit

            override fun onDone(id: String?) {
                ended(id, true)
            }

            @Deprecated("Still the one that every engine calls")
            override fun onError(id: String?) {
                ended(id, false)
            }

            override fun onError(
                id: String?,
                code: Int,
            ) {
                ended(id, false)
            }
        }

    companion object {
        val SPOKEN: AudioAttributes =
            AudioAttributes
                .Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build()
        private val WAITS_MS = longArrayOf(0, 500, 2_000)
        private const val PATIENCE_MS = 10_000L
    }
}
