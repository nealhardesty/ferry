package com.roadwaffle.ferry.ui.viewers

import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.LocalShell
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import uniffi.ferry_ffi.PlayableFile

/** Sound and video, played from where the file is: nothing is downloaded first (SPEC §9.5). */
@OptIn(UnstableApi::class)
@Composable
fun MediaViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val core = file.ferry.core
    var source by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(file.path) {
        var held: PlayableFile? = null
        try {
            if (file.archive != null) {
                source = Uri.fromFile(file.fetch()).toString()
                return@LaunchedEffect
            }
            val address = core.playAddress(file.locationId, file.path)
            held = address
            source = address.url
            // A paused player asks for nothing, and an address nobody uses ends.
            while (true) {
                delay((address.idleSeconds.toLong() * 1000 / RENEWALS).coerceAtLeast(1000))
                core.playRenew(address.registration)
            }
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            file.onProblem(error.problem())
        } finally {
            held?.let { quietly { core.playRelease(it.registration) } }
        }
    }
    val address = source ?: return Waiting(modifier)
    val player =
        remember(address) {
            ExoPlayer
                .Builder(context)
                .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).build(), false)
                .setHandleAudioBecomingNoisy(true)
                .build()
        }
    LaunchedEffect(player) {
        val listener =
            object : Player.Listener {
                override fun onPlayerError(error: PlaybackException) = file.onProblem(unreadable)

                override fun onPlayWhenReadyChanged(
                    playWhenReady: Boolean,
                    reason: Int,
                ) {
                    if (playWhenReady && !Sound.wants(context, player)) player.pause()
                }
            }
        player.addListener(listener)
        player.setMediaItem(MediaItem.fromUri(address))
        player.prepare()
        player.play()
        try {
            awaitCancellation()
        } finally {
            Sound.ends(context, player)
            player.release()
        }
    }
    LaunchedEffect(player) {
        while (true) {
            if (player.isPlaying) file.ferry.vaultFiles.used(file.locationId, file.archive?.path ?: file.path)
            delay(USE_MS)
        }
    }
    // It plays while it is looked at, and does not go on behind other apps.
    LifecycleStartEffect(player) { onStopOrDispose { player.pause() } }
    val two = LocalShell.current.two
    var silent by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(player, silent) { player.volume = if (silent) 0f else 1f }
    Box(modifier) {
        AndroidView(
            factory = { PlayerView(it).apply { setShowNextButton(false) } },
            modifier = Modifier.fillMaxSize(),
            onRelease = { it.player = null },
        ) { view ->
            view.setShowPreviousButton(false)
            // With sound alone there is nothing to see but the controls, so they stay.
            val sound = file.path.substringAfterLast('.').lowercase() in SOUND
            view.controllerShowTimeoutMs = if (sound) 0 else CONTROLS_MS
            view.player = player
        }
        // Two can play at once, and then one of them may have to be quiet.
        if (two) {
            FilledTonalIconButton({ silent = !silent }, Modifier.align(Alignment.TopEnd).padding(8.dp)) {
                Symbol(
                    if (silent) R.drawable.ic_sound_off else R.drawable.ic_sound_on,
                    description = stringResource(if (silent) R.string.viewer_sound_on else R.string.viewer_sound_off),
                )
            }
        }
    }
}

private const val RENEWALS = 4
private const val USE_MS = 1000L
private const val CONTROLS_MS = 3000
private val SOUND = setOf("mp3", "m4a", "aac", "flac", "ogg", "opus", "wav")
