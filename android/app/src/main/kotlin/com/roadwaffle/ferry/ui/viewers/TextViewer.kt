package com.roadwaffle.ferry.ui.viewers

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import com.roadwaffle.ferry.words.unreadable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A text file, to read and to copy from. */
@Composable
fun TextViewer(
    file: Viewed,
    modifier: Modifier = Modifier,
) {
    val text by file.text()
    Lines(text ?: return Waiting(modifier), modifier)
}

/** What is in a text file, once it is read. One that is no text says so. */
@Composable
internal fun Viewed.text(): State<String?> =
    produceState(null, path) {
        try {
            val bytes =
                if (archive == null) {
                    ferry.core.readSmall(locationId, path).bytes
                } else {
                    val at = fetch()
                    withContext(Dispatchers.IO) { at.takeIf { it.length() <= MOST }?.readBytes() }
                }
            val text = bytes?.let(::plainText)
            if (text == null) onProblem(unreadable) else value = text
        } catch (error: Exception) {
            if (error.isCancelled()) throw error
            onProblem(error.problem())
        }
    }

@Composable
internal fun Lines(
    text: String,
    modifier: Modifier = Modifier,
) {
    // One endless line would be laid out whole, and the screen would stand still meanwhile.
    val lines =
        remember(text) { text.split("\n").flatMap { if (it.length > LONGEST) it.chunked(LONGEST) else listOf(it) } }
    val style = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace)
    SelectionContainer(modifier) {
        LazyColumn {
            items(lines) {
                Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.onSurface, style = style)
            }
        }
    }
}

/** As much as the core gives of a file that is in no zip. */
private const val MOST = 1_048_576L
private const val LONGEST = 4000
