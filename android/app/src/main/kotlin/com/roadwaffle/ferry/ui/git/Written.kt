package com.roadwaffle.ferry.ui.git

import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import com.roadwaffle.ferry.words.GitText

/** Text somebody wrote on GitHub, to read and to copy from. A link opens in the browser. */
@Composable
internal fun Written(
    source: String,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    val text =
        remember(source, colors.primary) {
            GitText.of(source).annotated(colors.primary, colors.surfaceContainerHighest) { context.openPage(it) }
        }
    SelectionContainer(modifier) { Text(text, style = MaterialTheme.typography.bodyMedium) }
}

private fun GitText.annotated(
    link: Color,
    code: Color,
    onLink: (String) -> Unit,
): AnnotatedString =
    buildAnnotatedString {
        append(text)
        for (span in spans) {
            val to = span.to
            if (to != null) {
                val style = TextLinkStyles(SpanStyle(color = link, textDecoration = TextDecoration.Underline))
                addLink(LinkAnnotation.Clickable(to, style) { onLink(to) }, span.start, span.end)
                continue
            }
            val style =
                when (span.kind) {
                    GitText.Kind.STRONG -> SpanStyle(fontWeight = FontWeight.Bold)
                    GitText.Kind.STRESSED -> SpanStyle(fontStyle = FontStyle.Italic)
                    GitText.Kind.STRUCK -> SpanStyle(textDecoration = TextDecoration.LineThrough)
                    else -> SpanStyle(fontFamily = FontFamily.Monospace, background = code)
                }
            addStyle(style, span.start, span.end)
        }
    }
