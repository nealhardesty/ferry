package com.roadwaffle.ferry.ui.common

import android.animation.ValueAnimator
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.FloatState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Keys
import kotlinx.coroutines.delay
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

/** Whether Ferry's drawings move (SPEC §22.6): the person's own switch, and Android's setting for all animations. */
internal val LocalDecorated = staticCompositionLocalOf { false }

@Composable
internal fun Decorated(
    ferry: Ferry,
    content: @Composable () -> Unit,
) {
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    var system by remember { mutableStateOf(ValueAnimator.areAnimatorsEnabled()) }
    LifecycleResumeEffect(Unit) {
        system = ValueAnimator.areAnimatorsEnabled()
        onPauseOrDispose {}
    }
    CompositionLocalProvider(
        LocalDecorated provides (system && settings.loaded && settings.isOn(Keys.DECORATION)),
        content = content,
    )
}

/**
 * Seconds that have gone by, a few times each second, and only while the screen is looked at. It is read where
 * something is drawn and nowhere else, so that no layout follows from it. It is not an animation of Compose: one
 * without an end would keep Ferry from ever being idle, which tests and the battery both mind.
 */
@Composable
private fun rememberSeconds(
    moves: Boolean,
    atMost: Float = Float.MAX_VALUE,
): FloatState {
    val seconds = remember { mutableFloatStateOf(0f) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(moves, lifecycle) {
        if (!moves) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (seconds.floatValue < atMost) {
                delay(FRAME_MS)
                seconds.floatValue += FRAME_MS / 1000f
            }
        }
    }
    return seconds
}

private const val FRAME_MS = 83L

/** There and back in 3.2 seconds, slower at each shore. */
internal fun sway(seconds: Float): Float = ((1 - cos(seconds * 2 * PI / 3.2)) / 2).toFloat()

/** A small ferry on its line of water: as far across as the run is, or there and back while that is not known. */
@Composable
internal fun LittleFerry(
    fraction: Float?,
    color: Color,
    modifier: Modifier = Modifier,
) {
    val seconds = rememberSeconds(LocalDecorated.current && fraction == null)
    val still = !LocalDecorated.current
    Canvas(modifier.size(34.dp, 24.dp)) {
        val at = fraction?.coerceIn(0f, 1f) ?: if (still) 0.5f else sway(seconds.floatValue)
        val line = 2.dp.toPx()
        drawRoundRect(
            color.copy(alpha = 0.4f),
            Offset(0f, size.height - 2 * line),
            Size(size.width, line),
            CornerRadius(line),
        )
        val boat = 17.dp.toPx()
        ferry(Offset((size.width - boat) * at, size.height - 2 * line), boat, color)
    }
}

/** What is drawn above the words of an empty list. */
enum class Drawing {
    /** Two shores and the ferry between them: no syncs. */
    CROSSING,

    /** The ferry made fast at a pier: no transfers. */
    MOORED,

    /** Open water with a buoy: an empty folder. */
    OPEN_WATER,

    /** The line a ferry leaves behind it: nothing opened yet. */
    WAKE,
}

/** Whether there is height for a picture: on a phone on its side and with very large letters the words come first. */
@Composable
internal fun hasRoomForDrawing(): Boolean {
    val density = LocalDensity.current
    val height =
        with(density) {
            LocalWindowInfo.current.containerSize.height
                .toDp()
        }
    return height >= 560.dp && density.fontScale <= 1.5f
}

/** Drawn here and not a file. A screen reader hears nothing of it; the words below say all. */
@Composable
internal fun Scene(
    drawing: Drawing,
    modifier: Modifier = Modifier,
) {
    // It comes to rest, so that a screen left open does nothing for ever.
    val seconds = rememberSeconds(LocalDecorated.current, atMost = REST_S)
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    Canvas(
        modifier
            .widthIn(max = 260.dp)
            .fillMaxWidth()
            .height(120.dp)
            .clip(RoundedCornerShape(16.dp)),
    ) {
        val now = seconds.floatValue
        // Slower and slower until it rests.
        val swell = (1 - now / REST_S).coerceIn(0f, 1f)
        val colors = if (dark) NIGHT else DAY
        val bob = sin(now * 1.6f) * swell
        val sea = size.height * 0.72f
        when (drawing) {
            Drawing.CROSSING -> {
                drawCircle(colors.sun, 13.dp.toPx(), Offset(size.width * 0.72f, size.height * 0.22f))
                shore(colors, sea, left = true)
                shore(colors, sea, left = false)
                boat(colors, sea, 0.5f + 0.06f * sin(now * 0.5f) * swell, bob)
            }

            Drawing.MOORED -> {
                pier(colors, sea)
                boat(colors, sea, 0.42f, bob)
            }

            Drawing.OPEN_WATER -> {
                drawCircle(colors.sun, 13.dp.toPx(), Offset(size.width * 0.3f, size.height * 0.28f))
                buoy(colors, sea, bob)
            }

            Drawing.WAKE -> {
                boat(colors, sea, 0.74f, bob)
                for (i in 0..3) {
                    val x = size.width * (0.5f - i * 0.11f)
                    val line = 3.dp.toPx()
                    drawRoundRect(
                        colors.foam,
                        Offset(x, sea - (5 - i).dp.toPx()),
                        Size(size.width * (0.07f - i * 0.012f), line),
                        CornerRadius(line),
                        alpha = 1f - i * 0.2f,
                    )
                }
            }
        }
        water(colors.water, sea + 1.dp.toPx(), now * swell)
        water(colors.deep, sea + 13.dp.toPx(), -now * swell + 1.3f)
    }
}

private const val REST_S = 24f

private class Colors(
    val sun: Color,
    val land: Color,
    val water: Color,
    val deep: Color,
    val foam: Color,
    val hull: Color,
    val deck: Color,
    val red: Color,
)

private val DAY =
    Colors(
        sun = Color(0xFFFFB347),
        land = Color(0xFFB9C98F),
        water = Color(0xFF3FA3C2),
        deep = Color(0xFF1C7C9C),
        foam = Color(0xFF8CC7DA),
        hull = Color(0xFF0B3954),
        deck = Color(0xFFD9D2C3),
        red = Color(0xFFE4572E),
    )

private val NIGHT =
    Colors(
        sun = Color(0xFFE9DFC3),
        land = Color(0xFF4A5A3C),
        water = Color(0xFF1C7C9C),
        deep = Color(0xFF145C75),
        foam = Color(0xFF5FA9C0),
        hull = Color(0xFF7FA6BD),
        deck = Color(0xFFF6F1E7),
        red = Color(0xFFE4572E),
    )

/** The ferry of Ferry's own icon (docs/design/icon.svg), part by part. */
private object Shape {
    val HULL = path("M262,558H772L716,690H322Z")
    val STRIPE = path("M282,570h468v16h-468Z")
    val HOUSE = path("M412,406h230v76h-230ZM342,478h350v84h-350Z")
    val FUNNEL = path("M532,318h64v92h-64Z")
    val WINDOWS =
        path(
            "M440,428h174v28h-174ZM372,504h40v34h-40ZM436,504h40v34h-40ZM500,504h40v34h-40Z" +
                "M564,504h40v34h-40ZM628,504h40v34h-40Z",
        )
}

private fun path(data: String): Path = PathParser().parsePathString(data).toPath()

/** The ferry as one shape, [wide], standing on [at], its left end. */
private fun DrawScope.ferry(
    at: Offset,
    wide: Float,
    color: Color,
) {
    val scale = wide / 510f
    withTransform({
        translate(at.x - 262f * scale, at.y - 690f * scale)
        scale(scale, scale, Offset.Zero)
    }) {
        drawPath(Shape.HOUSE, color)
        drawPath(Shape.FUNNEL, color)
        drawPath(Shape.HULL, color)
    }
}

private fun DrawScope.boat(
    colors: Colors,
    sea: Float,
    at: Float,
    bob: Float,
) {
    val wide = 84.dp.toPx()
    val left = size.width * at - wide / 2
    val down = bob * 2.dp.toPx() + 6.dp.toPx()
    val scale = wide / 510f
    withTransform({
        rotate(bob * 1.5f, Offset(left + wide / 2, sea))
        translate(left - 262f * scale, sea + down - 690f * scale)
        scale(scale, scale, Offset.Zero)
    }) {
        drawPath(Shape.HOUSE, colors.deck)
        drawPath(Shape.FUNNEL, colors.red)
        drawPath(Shape.WINDOWS, DAY.hull)
        drawPath(Shape.HULL, colors.hull)
        drawPath(Shape.STRIPE, colors.red)
    }
}

private fun DrawScope.water(
    color: Color,
    top: Float,
    shift: Float,
) {
    val length = 44.dp.toPx()
    val high = 3.dp.toPx()
    val path = Path()
    path.moveTo(0f, size.height)
    var x = 0f
    while (x <= size.width + 4f) {
        path.lineTo(x.coerceAtMost(size.width), top + high * sin(x / length * 2 * PI.toFloat() + shift))
        x += 4f
    }
    path.lineTo(size.width, size.height)
    path.close()
    drawPath(path, color)
}

private fun DrawScope.shore(
    colors: Colors,
    sea: Float,
    left: Boolean,
) {
    val wide = size.width * 0.3f
    drawOval(
        colors.land,
        Offset(if (left) -wide / 2 else size.width - wide / 2, sea - 20.dp.toPx()),
        Size(wide, 44.dp.toPx()),
    )
}

private fun DrawScope.pier(
    colors: Colors,
    sea: Float,
) {
    val from = size.width * 0.62f
    val thick = 5.dp.toPx()
    drawRect(colors.deck, Offset(from, sea - 14.dp.toPx()), Size(size.width - from, thick))
    for (i in 0..2) {
        drawRect(
            colors.deck,
            Offset(from + i * (size.width - from) / 2.6f + thick, sea - 14.dp.toPx()),
            Size(thick, 30.dp.toPx()),
        )
    }
}

private fun DrawScope.buoy(
    colors: Colors,
    sea: Float,
    bob: Float,
) {
    val x = size.width * 0.62f
    val one = 1.dp.toPx()
    val deck = sea - 24 * one
    val keel = sea + 8 * one
    withTransform({
        rotate(bob * 5f, Offset(x, keel))
        translate(0f, bob * 2 * one)
    }) {
        drawRect(colors.hull, Offset(x - 1.5f * one, sea - 40 * one), Size(3 * one, 30 * one))
        drawCircle(colors.sun, 5 * one, Offset(x, sea - 42 * one))
        val body =
            Path().apply {
                moveTo(x - 6 * one, deck)
                lineTo(x + 6 * one, deck)
                lineTo(x + 13 * one, keel)
                lineTo(x - 13 * one, keel)
                close()
            }
        drawPath(body, colors.red)
    }
}
