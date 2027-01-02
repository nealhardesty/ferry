package com.roadwaffle.ferry.ui.viewers

import android.app.PendingIntent
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.graphics.Rect
import android.graphics.drawable.Icon
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.core.app.PictureInPictureModeChangedInfo
import androidx.core.content.ContextCompat
import androidx.core.util.Consumer
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import com.roadwaffle.ferry.R

/** Whether Ferry is in the system's small window over other apps, where there is room for the film alone. */
@Composable
internal fun isSmallWindow(): Boolean {
    val activity = LocalActivity.current as? ComponentActivity ?: return false
    var small by remember { mutableStateOf(activity.isInPictureInPictureMode) }
    DisposableEffect(activity) {
        val listener = Consumer<PictureInPictureModeChangedInfo> { small = it.isInPictureInPictureMode }
        activity.addOnPictureInPictureModeChangedListener(listener)
        onDispose { activity.removeOnPictureInPictureModeChangedListener(listener) }
    }
    return small
}

/** A film that plays goes on in the small window when somebody leaves Ferry. One that stands still does not. */
@Composable
internal fun GoesSmall(
    player: Player,
    /** Whether the film may be seen outside Ferry. */
    allowed: Boolean,
    /** Where the film is in the window. */
    place: Rect?,
) {
    val activity = LocalActivity.current as? ComponentActivity ?: return
    if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
    var window by remember { mutableStateOf<SmallWindow?>(null) }
    DisposableEffect(activity, player, allowed) {
        if (!allowed) return@DisposableEffect onDispose {}
        val small = SmallWindow(activity, player, place)
        small.begin()
        window = small
        onDispose {
            window = null
            small.end()
        }
    }
    LaunchedEffect(window, place) { place?.let { window?.placed(it) } }
}

private class SmallWindow(
    private val activity: ComponentActivity,
    private val player: Player,
    private var place: Rect?,
) {
    private val listener =
        object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) = tell()

            override fun onVideoSizeChanged(videoSize: VideoSize) = tell()
        }

    /** The one button of the small window. */
    private val button =
        object : BroadcastReceiver() {
            override fun onReceive(
                context: Context,
                intent: Intent,
            ) = if (player.isPlaying) player.pause() else player.play()
        }

    /** Where the film stands now, so that it shrinks from there. */
    fun placed(at: Rect) {
        if (at == place) return
        place = at
        tell()
    }

    fun begin() {
        player.addListener(listener)
        ContextCompat.registerReceiver(activity, button, IntentFilter(ACTION), ContextCompat.RECEIVER_NOT_EXPORTED)
        tell()
    }

    fun end() {
        player.removeListener(listener)
        activity.unregisterReceiver(button)
        activity.setPictureInPictureParams(PictureInPictureParams.Builder().setAutoEnterEnabled(false).build())
    }

    private fun tell() = activity.setPictureInPictureParams(params())

    private fun params(): PictureInPictureParams {
        val plays = player.isPlaying
        val words = activity.getString(if (plays) R.string.slideshow_pause else R.string.slideshow_play)
        val act =
            PendingIntent.getBroadcast(
                activity,
                0,
                Intent(ACTION).setPackage(activity.packageName),
                PendingIntent.FLAG_IMMUTABLE,
            )
        val icon = Icon.createWithResource(activity, if (plays) R.drawable.ic_pause else R.drawable.ic_play)
        val params = PictureInPictureParams.Builder().setActions(listOf(RemoteAction(icon, words, words, act)))
        shape(player.videoSize.width, player.videoSize.height)?.let { (wide, high) ->
            params.setAspectRatio(Rational(wide, high))
        }
        params.setAutoEnterEnabled(plays).setSeamlessResizeEnabled(true)
        params.setSourceRectHint(place)
        return params.build()
    }

    private companion object {
        const val ACTION = "com.roadwaffle.ferry.PLAY_OR_PAUSE"
    }
}

/** The shape of a film for the small window, as near as Android takes it: it refuses anything narrower or wider. */
internal fun shape(
    width: Int,
    height: Int,
): Pair<Int, Int>? {
    if (width <= 0 || height <= 0) return null
    val ratio = width.toDouble() / height
    return when {
        ratio > WIDEST -> 239 to 100
        ratio < 1 / WIDEST -> 100 to 239
        else -> width to height
    }
}

private const val WIDEST = 2.39
