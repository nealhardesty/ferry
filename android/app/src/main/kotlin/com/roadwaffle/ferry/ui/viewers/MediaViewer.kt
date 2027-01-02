package com.roadwaffle.ferry.ui.viewers

import android.graphics.Rect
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
import androidx.compose.ui.graphics.toAndroidRect
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.roundToIntRect
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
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
import java.util.concurrent.atomic.AtomicBoolean

/** Sound and video, played from where the file is: nothing is downloaded first (SPEC §9.5). */
@OptIn(UnstableApi::class)
@Composable
fun MediaViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val core = file.ferry.core
    val slides = file.slides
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
    // Its own end, or the next page, is no reason to stop a slideshow.
    val leaves = remember(player) { AtomicBoolean() }
    LaunchedEffect(player) {
        val listener =
            object : Player.Listener {
                override fun onPlayerError(error: PlaybackException) = file.onProblem(unreadable)

                override fun onPlayWhenReadyChanged(
                    playWhenReady: Boolean,
                    reason: Int,
                ) {
                    if (playWhenReady && !Sound.wants(context, player)) player.pause()
                    // A call, or headphones pulled out: the slideshow does not go on past a film that stands.
                    val stands = !player.playWhenReady && player.playbackState != Player.STATE_ENDED
                    if (stands && !leaves.get() && slides?.playing == true) slides.stop()
                }

                override fun onPlaybackStateChanged(playbackState: Int) {
                    if (playbackState == Player.STATE_ENDED && slides?.playing == true) slides.ended = file.path
                }
            }
        player.addListener(listener)
        player.setMediaItem(MediaItem.fromUri(address))
        player.prepare()
        // Nothing makes a sound unasked: only a slideshow begins by itself.
        try {
            awaitCancellation()
        } finally {
            Sound.ends(context, player)
            player.release()
        }
    }
    if (slides != null) {
        LaunchedEffect(player, slides.playing) {
            if (!slides.playing) return@LaunchedEffect player.pause()
            if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
            player.play()
        }
    }
    LaunchedEffect(player) {
        while (true) {
            if (player.isPlaying) file.ferry.vaultFiles.used(file.locationId, file.archive?.path ?: file.path)
            delay(USE_MS)
        }
    }
    // It plays while it is looked at, and does not go on behind other apps.
    LifecycleStartEffect(player) {
        leaves.set(false)
        onStopOrDispose {
            leaves.set(true)
            player.pause()
        }
    }
    val shell = LocalShell.current
    val two = shell.two
    val small = isSmallWindow()
    val places by file.ferry.places.state
        .collectAsStateWithLifecycle()
    val lock by file.ferry.lock.state
        .collectAsStateWithLifecycle()
    // Nothing of a vault is shown outside Ferry (SPEC §10.5), nor of a Ferry that locks when it is left.
    val mayLeave = slides == null && !isSound(file.path) && places.mayRemember(file.locationId) && !lock.enabled
    var place by remember { mutableStateOf<Rect?>(null) }
    GoesSmall(player, mayLeave && shell.immersed, place)
    var silent by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(player, silent) { player.volume = if (silent) 0f else 1f }
    Box(modifier) {
        AndroidView(
            factory = { PlayerView(it).apply { setShowNextButton(false) } },
            modifier =
                Modifier.fillMaxSize().onGloballyPositioned {
                    // In the small window it would only say where the small one is.
                    if (!small) place = it.boundsInWindow().roundToIntRect().toAndroidRect()
                },
            onRelease = { it.player = null },
        ) { view ->
            view.setShowPreviousButton(false)
            // While a slideshow plays there is only the film.
            view.useController = !small && (slides == null || !(slides.playing || slides.full))
            // With sound alone there is nothing to see but the controls, so they stay.
            view.controllerShowTimeoutMs = if (isSound(file.path)) 0 else CONTROLS_MS
            view.player = player
        }
        // Two can play at once, and then one of them may have to be quiet.
        if (two && !small) {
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

/** Sound alone, with nothing to see. */
internal fun isSound(path: String) = path.substringAfterLast('.').lowercase() in SOUND

private val SOUND = setOf("mp3", "m4a", "aac", "flac", "ogg", "opus", "wav")
