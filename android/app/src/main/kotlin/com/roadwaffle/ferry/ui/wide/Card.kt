package com.roadwaffle.ferry.ui.wide

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp

private val CARD_WIDTH = 560.dp
private val CARD_HEIGHT = 720.dp
private const val SCRIM = 0.4f

/**
 * What an iPad shows in a sheet: a card over the rest in a wide window, a whole screen in a narrow one.
 * What is in it is the same at every size, so a form that is half filled stays so when the phone is folded.
 */
@Composable
fun Card(
    shown: Boolean,
    onDismiss: () -> Unit,
    content: @Composable () -> Unit,
) {
    val card = LocalShell.current.plan.card
    val there by animateFloatAsState(if (shown) 1f else 0f, label = "card")
    val colors = MaterialTheme.colorScheme
    Box(
        when {
            // Composed all the same: its stack of screens has to be there before one is opened.
            !shown && there == 0f -> {
                Modifier.requiredSize(0.dp)
            }

            card -> {
                Modifier
                    .fillMaxSize()
                    .graphicsLayer { alpha = there }
                    .background(colors.scrim.copy(alpha = SCRIM))
                    // Nothing under it is touched, and a tap beside it closes it.
                    .pointerInput(Unit) { detectTapGestures { onDismiss() } }
                    .safeDrawingPadding()
                    .padding(24.dp)
                    .aboveFold()
            }

            else -> {
                Modifier.fillMaxSize()
            }
        },
        Alignment.Center,
    ) {
        Surface(
            modifier =
                Modifier
                    .then(
                        if (card) {
                            Modifier
                                .widthIn(max = CARD_WIDTH)
                                .heightIn(max = CARD_HEIGHT)
                                .consumeWindowInsets(WindowInsets.safeDrawing)
                                // A tap on its own ground is not one beside it.
                                .pointerInput(Unit) { detectTapGestures {} }
                        } else {
                            Modifier
                        },
                    ).fillMaxSize()
                    .focusGroup()
                    .testTag("card"),
            shape = if (card) RoundedCornerShape(28.dp) else RectangleShape,
            // A whole screen brings its own ground, and lets what is under it be seen as it goes.
            color = if (card) colors.surface else Color.Transparent,
            contentColor = colors.onSurface,
            shadowElevation = if (card) 6.dp else 0.dp,
        ) {
            CompositionLocalProvider(
                LocalPaneWidth provides if (card) CARD_WIDTH else LocalPaneWidth.current,
                LocalBarStart provides BarStart(root = card, closes = card),
                content = content,
            )
        }
    }
}
