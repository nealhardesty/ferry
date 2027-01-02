package com.roadwaffle.ferry.ui.viewers.pdf.words

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.roadwaffle.ferry.MainActivity
import com.roadwaffle.ferry.R

/**
 * The phone round the voice (SPEC §22.10): the sound, which one app has at a time; the buttons of the lock screen, the
 * notification and headphones; and a service, so that it goes on with the screen locked. One document is read at a time.
 */
internal class PhoneStage private constructor(
    private val context: Context,
) : Stage {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val notices = context.getSystemService(NotificationManager::class.java)
    private val awake =
        context
            .getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Ferry:ReadAloud")
            .apply { setReferenceCounted(false) }
    private val main = Handler(Looper.getMainLooper())
    private var session: MediaSession? = null
    private var sound: AudioFocusRequest? = null
    private var listens = false
    private var isSpeaking = false
    private var silence: AudioTrack? = null
    val isOn get() = session != null
    var speech: PdfSpeech? = null
        private set

    override fun enter(speech: PdfSpeech): Boolean {
        this.speech?.takeIf { it !== speech }?.stop()
        if (!takeSound()) return false
        this.speech = speech
        main.removeCallbacks(giveUp)
        if (!listens) {
            val noisy = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            ContextCompat.registerReceiver(context, unplugged, noisy, ContextCompat.RECEIVER_NOT_EXPORTED)
            listens = true
        }
        awake.acquire(LONGEST_MS)
        beHeard()
        if (session == null) session = MediaSession(context, "Ferry").apply { setCallback(buttons) }
        show(isSpeaking = true)
        try {
            if (!SpeechService.isHere) {
                ContextCompat.startForegroundService(context, Intent(context, SpeechService::class.java))
            }
        } catch (_: IllegalStateException) {
            // Not allowed from behind other apps. It reads on for as long as Android leaves Ferry be.
        }
        return true
    }

    override fun pause(
        speech: PdfSpeech,
        yields: Boolean,
    ) {
        if (this.speech !== speech) return
        rest()
        if (yields) giveSound()
        show(isSpeaking = false)
        main.removeCallbacks(giveUp)
        main.postDelayed(giveUp, PAUSED_MS)
    }

    override fun leave(speech: PdfSpeech) {
        if (this.speech !== speech) return
        this.speech = null
        rest()
        giveSound()
        clear()
    }

    /** Ferry's own player begins: the buttons are the player's, until the voice goes on. */
    fun playerBegan() {
        speech?.pause() ?: return
        clear()
    }

    /** What it may say has changed: the app lock was switched. */
    override fun tellAnew() {
        show(isSpeaking)
    }

    /** Paused for so long, it is forgotten: the buttons go, and the document stays where it is. */
    private val giveUp = Runnable { clear() }

    private fun clear() {
        main.removeCallbacks(giveUp)
        session?.release()
        session = null
        // One that is only on its way may not be stopped: it goes by itself once it has come.
        if (!SpeechService.isHere) return
        SpeechService.isHere = false
        context.stopService(Intent(context, SpeechService::class.java))
    }

    /**
     * The buttons of headphones go to the app that made a sound last. The voice is another app's, so that without a
     * sound of its own Ferry would never be asked: half a second of silence is one (SPEC §27, 2027-01-01).
     */
    private fun beHeard() {
        silence?.release()
        silence =
            runCatching {
                AudioTrack
                    .Builder()
                    .setAudioAttributes(PhoneVoice.SPOKEN)
                    .setAudioFormat(
                        AudioFormat
                            .Builder()
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setSampleRate(SILENCE_BYTES)
                            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                            .build(),
                    ).setTransferMode(AudioTrack.MODE_STATIC)
                    .setBufferSizeInBytes(SILENCE_BYTES)
                    .build()
                    .apply {
                        write(ByteArray(SILENCE_BYTES), 0, SILENCE_BYTES)
                        play()
                    }
            }.getOrNull()
    }

    private fun rest() {
        silence?.release()
        silence = null
        if (awake.isHeld) awake.release()
        if (listens) context.unregisterReceiver(unplugged)
        listens = false
    }

    private fun takeSound(): Boolean {
        if (sound != null) return true
        val ask =
            AudioFocusRequest
                .Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(PhoneVoice.SPOKEN)
                // Words under another sound are not understood: it waits instead.
                .setWillPauseWhenDucked(true)
                .setOnAudioFocusChangeListener({ change ->
                    when (change) {
                        AudioManager.AUDIOFOCUS_GAIN -> {
                            speech?.mayGoOn()
                        }

                        AudioManager.AUDIOFOCUS_LOSS -> {
                            sound = null
                            speech?.pause()
                        }

                        else -> {
                            speech?.interrupted()
                        }
                    }
                }, main)
                .build()
        if (audio.requestAudioFocus(ask) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
        sound = ask
        return true
    }

    private fun giveSound() {
        sound?.let(audio::abandonAudioFocusRequest)
        sound = null
    }

    /** Headphones pulled out: not on through the loudspeaker. */
    private val unplugged =
        object : BroadcastReceiver() {
            override fun onReceive(
                context: Context,
                intent: Intent,
            ) {
                speech?.pause()
            }
        }

    private val buttons =
        object : MediaSession.Callback() {
            override fun onPlay() {
                speech?.resume()
            }

            override fun onPause() {
                speech?.pause()
            }

            override fun onSkipToNext() {
                speech?.skip(1)
            }

            override fun onSkipToPrevious() {
                speech?.skip(-1)
            }

            override fun onStop() {
                speech?.stop()
            }

            override fun onCustomAction(
                action: String,
                extras: Bundle?,
            ) {
                if (action == STOP) speech?.stop()
            }
        }

    private fun title() = speech?.title() ?: context.getString(R.string.app_name)

    private fun show(isSpeaking: Boolean) {
        this.isSpeaking = isSpeaking
        val session = session ?: return
        session.setMetadata(MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, title()).build())
        session.setPlaybackState(
            PlaybackState
                .Builder()
                .setActions(ACTIONS)
                .setState(
                    if (isSpeaking) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
                    PlaybackState.PLAYBACK_POSITION_UNKNOWN,
                    if (isSpeaking) 1f else 0f,
                ).addCustomAction(STOP, context.getString(R.string.speech_stop), R.drawable.ic_close)
                .build(),
        )
        session.isActive = true
        notices.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.speech), NotificationManager.IMPORTANCE_LOW),
        )
        // Before the service is there it brings this with it; Android then shows the newer of the two.
        if (SpeechService.isHere) notices.notify(ID, notification())
    }

    /** With a session in it Android shows it where sound is shown, and asks for no permission. */
    fun notification(): Notification {
        fun button(
            icon: Int,
            words: Int,
            action: String,
        ) = Notification.Action
            .Builder(
                Icon.createWithResource(context, icon),
                context.getString(words),
                PendingIntent.getService(
                    context,
                    action.hashCode(),
                    Intent(context, SpeechService::class.java).setAction(action),
                    PendingIntent.FLAG_IMMUTABLE,
                ),
            ).build()
        val open =
            PendingIntent.getActivity(
                context,
                ID,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE,
            )
        return Notification
            .Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_sound_on)
            .setContentTitle(title())
            .setContentIntent(open)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(isSpeaking)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .addAction(button(R.drawable.ic_skip_previous, R.string.speech_previous, BACK))
            .addAction(
                if (isSpeaking) {
                    button(R.drawable.ic_pause, R.string.speech_pause, TOGGLE)
                } else {
                    button(R.drawable.ic_play, R.string.speech_go_on, TOGGLE)
                },
            ).addAction(button(R.drawable.ic_skip_next, R.string.speech_next, NEXT))
            .addAction(button(R.drawable.ic_close, R.string.speech_stop, STOP))
            .setStyle(
                Notification
                    .MediaStyle()
                    .setMediaSession(session?.sessionToken)
                    .setShowActionsInCompactView(0, 1, 2),
            ).build()
    }

    fun press(action: String?) {
        when (action) {
            BACK -> speech?.skip(-1)
            NEXT -> speech?.skip(1)
            TOGGLE -> speech?.toggle()
            STOP -> speech?.stop()
        }
    }

    companion object {
        const val ID = 3
        private const val CHANNEL = "reading"
        private const val BACK = "com.roadwaffle.ferry.speech.BACK"
        private const val NEXT = "com.roadwaffle.ferry.speech.NEXT"
        private const val TOGGLE = "com.roadwaffle.ferry.speech.TOGGLE"
        private const val STOP = "com.roadwaffle.ferry.speech.STOP"

        /** Half a second of 16 bits at 8000 a second. */
        private const val SILENCE_BYTES = 8_000
        private const val PAUSED_MS = 600_000L

        /** A night's reading, and not for ever should something go wrong. */
        private const val LONGEST_MS = 12 * 3_600_000L
        private const val ACTIONS =
            PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
                PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_STOP

        // The context is the application's, which lives as long as this does.
        @SuppressLint("StaticFieldLeak")
        private var made: PhoneStage? = null

        fun of(context: Context) = made ?: PhoneStage(context.applicationContext).also { made = it }

        /** For Ferry's own player, which need not know whether anything was ever read aloud. */
        fun playerBegan() {
            made?.playerBegan()
        }
    }
}

/** Keeps Ferry there while it reads aloud and nobody is looking. It does nothing itself. */
class SpeechService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        val stage = PhoneStage.of(this)
        if (intent?.action != null) {
            stage.press(intent.action)
            if (!stage.isOn) stopSelf()
            return START_NOT_STICKY
        }
        // Android wants the notification even when it was all over before the service was there.
        ServiceCompat.startForeground(
            this,
            PhoneStage.ID,
            stage.notification(),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
        isHere = stage.isOn
        if (!isHere) stopSelf(startId)
        return START_NOT_STICKY
    }

    /** Ferry was swiped away, and with it the document. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        PhoneStage.of(this).speech?.stop()
    }

    override fun onDestroy() {
        isHere = false
    }

    companion object {
        internal var isHere = false
    }
}
