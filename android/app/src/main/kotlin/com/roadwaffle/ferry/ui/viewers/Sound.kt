package com.roadwaffle.ferry.ui.viewers

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import androidx.media3.common.Player
import com.roadwaffle.ferry.ui.viewers.pdf.words.PhoneStage

/**
 * Ferry asks for the phone's sound once, for all its players together. A player that asked by itself would
 * silence the one in the other pane, since Android gives the sound to one at a time. What other apps do holds
 * for all: a call pauses them, and those it paused go on after it.
 */
object Sound {
    private val players = mutableSetOf<Player>()
    private val paused = mutableSetOf<Player>()
    private var request: AudioFocusRequest? = null

    private fun Context.audio() = getSystemService(AudioManager::class.java)

    /** To be called before a player starts, and each time it goes on. Whether it may. */
    fun wants(
        context: Context,
        player: Player,
    ): Boolean {
        players += player
        PhoneStage.playerBegan()
        if (request != null) return true
        val ask =
            AudioFocusRequest
                .Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
                .setOnAudioFocusChangeListener { change ->
                    when (change) {
                        AudioManager.AUDIOFOCUS_GAIN -> {
                            paused.toList().forEach { it.play() }
                            paused.clear()
                        }

                        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                            paused += players.filter { it.playWhenReady }
                            players.forEach { it.pause() }
                        }

                        AudioManager.AUDIOFOCUS_LOSS -> {
                            request = null
                            paused.clear()
                            players.forEach { it.pause() }
                        }
                    }
                }.build()
        if (context.audio().requestAudioFocus(ask) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
        request = ask
        return true
    }

    /** It is over. The sound is given back when no player is left. */
    fun ends(
        context: Context,
        player: Player,
    ) {
        players -= player
        paused -= player
        if (players.isEmpty()) {
            request?.let { context.audio().abandonAudioFocusRequest(it) }
            request = null
        }
    }
}
