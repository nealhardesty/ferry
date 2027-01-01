package com.roadwaffle.ferry.ui.common

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** What marks a line that only one of two files has. */
internal const val ADDED = "+"
internal const val REMOVED = "\u2212"

/** How strong a marked line's ground is. */
internal const val LINE_TINT = 0.18f

/**
 * One line of a file beside another: its number, its sign and its text. The sign says what the tint does, for
 * whoever cannot tell the tints apart.
 */
@Composable
internal fun LineRow(
    number: UInt?,
    sign: String,
    text: String,
    tint: Color,
    /** What is read aloud; `null` where the row it is in says it. */
    spoken: String?,
    modifier: Modifier = Modifier,
) {
    val style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace)
    Row(
        modifier
            .fillMaxWidth()
            .background(tint)
            .padding(end = 8.dp)
            .then(
                if (spoken == null) {
                    Modifier
                } else {
                    Modifier.semantics(mergeDescendants = true) { contentDescription = spoken }
                },
            ),
    ) {
        Text(
            number?.toString().orEmpty(),
            Modifier.width(44.dp).padding(end = 6.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.End,
            style = style,
        )
        Text(sign, Modifier.width(14.dp), style = style)
        Text(text.trimEnd('\n', '\r'), Modifier.weight(1f), style = style)
    }
}
