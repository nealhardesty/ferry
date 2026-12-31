package com.roadwaffle.ferry.ui.browse

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Drawn
import com.roadwaffle.ferry.runtime.Thumbnails
import com.roadwaffle.ferry.ui.common.Symbol
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemKind

/** What a file looks like, or the symbol of its kind until that is known and where there is none (SPEC §9.6). */
@Composable
fun FileIcon(
    thumbnails: Thumbnails,
    item: BrowseItem,
    side: Dp = 40.dp,
    large: Boolean = false,
) {
    val forgotten by thumbnails.forgotten.collectAsStateWithLifecycle()
    val dots = with(LocalDensity.current) { side.roundToPx() }
    val key = Thumbnails.key(item, large, dots)
    var picture by remember(key, forgotten) { mutableStateOf<Bitmap?>(thumbnails.ready(item, large, dots)) }
    // Off the screen this ends, and with it the question to the core.
    LaunchedEffect(key, forgotten) { if (picture == null) picture = thumbnails.of(item, large, dots) }
    val shape = RoundedCornerShape(minOf(side * ROUND, 12.dp))
    Box(Modifier.size(side).alpha(if (item.hidden) FAINT else 1f), Alignment.Center) {
        val drawn = picture
        if (drawn == null) {
            Symbol(
                item.icon(),
                Modifier.size(if (side > SMALL) side * PART else 24.dp),
                tint =
                    if (item.kind == ItemKind.FOLDER) {
                        MaterialTheme.colorScheme.primary
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
            )
            return@Box
        }
        // Nothing is said of it: the name is beside it.
        Image(
            remember(drawn) { drawn.asImageBitmap() },
            contentDescription = null,
            Modifier.size(side).clip(shape).border(0.5.dp, MaterialTheme.colorScheme.outlineVariant, shape),
            contentScale = ContentScale.Crop,
        )
        if (Drawn.of(item.path) == Drawn.FILM) {
            Symbol(
                R.drawable.ic_play_circle,
                Modifier
                    .align(Alignment.BottomStart)
                    .padding(side * EDGE)
                    .background(Color.Black.copy(alpha = 0.5f), CircleShape)
                    .size(if (side > SMALL) 24.dp else 16.dp),
                tint = Color.White,
            )
        }
    }
}

private val SMALL = 40.dp
private const val ROUND = 0.16f
private const val PART = 0.6f
private const val EDGE = 0.05f
private const val FAINT = 0.5f
