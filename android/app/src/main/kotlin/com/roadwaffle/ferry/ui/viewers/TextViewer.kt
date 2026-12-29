package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable

/** A text file, to read and to copy from. */
@Composable
fun TextViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val lines by produceState<List<String>?>(null, file.path) {
        try {
            val text =
                plainText(
                    file.ferry.core
                        .readSmall(file.locationId, file.path)
                        .bytes,
                )
            if (text == null) {
                file.onProblem(unreadable)
            } else {
                // One endless line would be laid out whole, and the screen would stand still meanwhile.
                value = text.split("\n").flatMap { if (it.length > LONGEST) it.chunked(LONGEST) else listOf(it) }
            }
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            file.onProblem(error.problem())
        }
    }
    val shown = lines ?: return Waiting(modifier)
    val style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace)
    SelectionContainer(modifier) {
        LazyColumn {
            items(
                shown,
            ) { Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.onSurface, style = style) }
        }
    }
}

private const val LONGEST = 4000
