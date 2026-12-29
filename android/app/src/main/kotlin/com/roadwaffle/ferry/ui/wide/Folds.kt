package com.roadwaffle.ferry.ui.wide

import android.app.Activity
import android.view.Gravity
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogWindowProvider
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker

/** The fold while it parts the window: half open, or with a hinge between two screens. Flat, there is none. */
val LocalFold = compositionLocalOf<Fold?> { null }

@Composable
fun rememberFold(): Fold? {
    val activity: Activity = LocalActivity.current ?: return null
    val density = LocalDensity.current.density
    val parted by produceState<FoldingFeature?>(null, activity) {
        WindowInfoTracker.getOrCreate(activity).windowLayoutInfo(activity).collect { info ->
            value = info.displayFeatures.filterIsInstance<FoldingFeature>().firstOrNull { it.isSeparating }
        }
    }
    return parted?.let {
        val upright = it.orientation == FoldingFeature.Orientation.VERTICAL
        val from = if (upright) it.bounds.left else it.bounds.top
        val to = if (upright) it.bounds.right else it.bounds.bottom
        Fold(upright, (from / density).toInt(), (to / density).toInt())
    }
}

/** Keeps what stands in the middle of a window clear of a fold that lies across it, in the upper half. */
@Composable
fun Modifier.aboveFold(fold: Fold? = LocalFold.current): Modifier {
    if (fold == null || fold.upright) return this
    val height =
        with(LocalDensity.current) {
            LocalWindowInfo.current.containerSize.height
                .toDp()
        }
    return padding(bottom = (height - fold.from.dp).coerceIn(0.dp, height))
}

/** Said inside a dialog: it moves out of the middle of the window when a fold is there. */
@Composable
fun AwayFromFold() {
    val fold = LocalFold.current ?: return
    val view = LocalView.current
    SideEffect {
        val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
        window.setGravity(if (fold.upright) Gravity.END or Gravity.CENTER_VERTICAL else Gravity.TOP)
    }
}
