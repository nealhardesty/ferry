package com.roadwaffle.ferry.ui.wide

import androidx.annotation.DrawableRes
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.common.Symbol

/** One row of the sidebar. The one whose content is beside it has a ground of its own and a heavier name. */
@Composable
fun SidebarRow(
    title: String,
    @DrawableRes icon: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    detail: String? = null,
    detailColor: Color = Color.Unspecified,
    tint: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    /** `null` for a row that leads nowhere that stays, such as Add Location. */
    marked: Boolean? = false,
    indent: Dp = 0.dp,
    onMenu: (() -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    val isMarked = marked == true
    val large = LocalDensity.current.fontScale >= LARGE_TEXT
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = modifier.padding(horizontal = 12.dp),
        shape = shape,
        color = if (isMarked) colors.secondaryContainer else Color.Transparent,
        contentColor = if (isMarked) colors.onSecondaryContainer else colors.onSurface,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier
                    .weight(1f)
                    .clip(shape)
                    .then(if (onMenu == null) Modifier else Modifier.onSecondaryClick(onMenu))
                    .combinedClickable(
                        onLongClickLabel = onMenu?.let { stringResource(R.string.more) },
                        onLongClick = onMenu,
                        onClick = onClick,
                    ).then(if (marked == null) Modifier else Modifier.semantics { selected = isMarked })
                    .heightIn(min = 48.dp)
                    .padding(start = 12.dp + indent, end = 8.dp, top = 6.dp, bottom = 6.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Symbol(icon, Modifier.size(24.dp), tint = if (isMarked) colors.onSecondaryContainer else tint)
                Column(Modifier.weight(1f)) {
                    Text(
                        title,
                        fontWeight = if (isMarked) FontWeight.SemiBold else FontWeight.Normal,
                        maxLines = if (large) 3 else 1,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    if (detail != null) {
                        Text(
                            detail,
                            color =
                                when {
                                    isMarked -> colors.onSecondaryContainer
                                    detailColor == Color.Unspecified -> colors.onSurfaceVariant
                                    else -> detailColor
                                },
                            maxLines = if (large) 3 else 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
            trailing?.invoke()
        }
    }
}

private val shape = RoundedCornerShape(16.dp)
private const val LARGE_TEXT = 1.5f

/** The other button of a mouse, which Android's own long press does not cover. */
fun Modifier.onSecondaryClick(work: () -> Unit): Modifier =
    pointerInput(work) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            if (currentEvent.buttons.isSecondaryPressed) {
                currentEvent.changes.forEach { it.consume() }
                work()
            }
        }
    }
