package com.roadwaffle.ferry.ui.editor

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import com.roadwaffle.ferry.ui.editor.color.Ink
import com.roadwaffle.ferry.ui.editor.color.colorId
import io.github.rosemoe.sora.widget.schemes.EditorColorScheme

/** The editor in the app's colors, and the inks on them. */
internal class EditorColors(
    colors: ColorScheme,
) : EditorColorScheme() {
    init {
        val isDark = colors.surface.luminance() < HALF
        val set = { id: Int, color: Color -> setColor(id, color.toArgb()) }
        set(WHOLE_BACKGROUND, colors.surface)
        set(LINE_NUMBER_BACKGROUND, colors.surface)
        set(LINE_DIVIDER, Color.Transparent)
        set(TEXT_NORMAL, colors.onSurface)
        set(LINE_NUMBER, colors.onSurfaceVariant)
        set(LINE_NUMBER_CURRENT, colors.primary)
        set(CURRENT_LINE, colors.onSurface.copy(alpha = CURRENT))
        set(SELECTION_INSERT, colors.primary)
        set(SELECTION_HANDLE, colors.primary)
        set(SELECTED_TEXT_BACKGROUND, colors.primary.copy(alpha = SELECTED))
        // The letters keep their colors under a selection.
        set(TEXT_SELECTED, Color.Transparent)
        set(MATCHED_TEXT_BACKGROUND, if (isDark) Color(0x66FFD54F) else Color(0x66FFC107))
        set(MATCHED_TEXT_BORDER, Color.Transparent)
        set(HIGHLIGHTED_DELIMITERS_BACKGROUND, colors.primary.copy(alpha = SELECTED))
        set(HIGHLIGHTED_DELIMITERS_BORDER, colors.primary)
        set(HIGHLIGHTED_DELIMITERS_FOREGROUND, Color.Transparent)
        set(HIGHLIGHTED_DELIMITERS_UNDERLINE, Color.Transparent)
        set(SCROLL_BAR_THUMB, colors.outlineVariant)
        set(SCROLL_BAR_THUMB_PRESSED, colors.primary)
        set(SCROLL_BAR_TRACK, Color.Transparent)
        set(NON_PRINTABLE_CHAR, colors.outlineVariant)
        set(HARD_WRAP_MARKER, Color.Transparent)
        for (ink in Ink.entries) set(ink.colorId(), ink.color(isDark) ?: quiet(ink, colors))
    }

    private fun quiet(
        ink: Ink,
        colors: ColorScheme,
    ) = if (ink == Ink.COMMENT || ink == Ink.PUNCTUATION) colors.onSurfaceVariant else colors.onSurface

    private companion object {
        const val HALF = 0.5f
        const val CURRENT = 0.06f
        const val SELECTED = 0.3f
    }
}

/** The color of an ink on a light and on a dark ground; `null` for what has the color of text. */
internal fun Ink.color(isDark: Boolean): Color? =
    when (this) {
        Ink.STRING -> if (isDark) Color(0xFFFF8A80) else Color(0xFFB3261E)
        Ink.NUMBER -> if (isDark) Color(0xFFFFB866) else Color(0xFF9A4A00)
        Ink.KEYWORD -> if (isDark) Color(0xFFD9A6FF) else Color(0xFF8A2BB5)
        Ink.TYPE -> if (isDark) Color(0xFF7FDDE4) else Color(0xFF0B6E75)
        Ink.FUNCTION, Ink.LINK -> if (isDark) Color(0xFF8FB8FF) else Color(0xFF1F56C4)
        Ink.PROPERTY -> if (isDark) Color(0xFFBFE07A) else Color(0xFF3F5A00)
        Ink.TEXT, Ink.COMMENT, Ink.PUNCTUATION, Ink.HEADING, Ink.STRONG, Ink.EMPHASIS -> null
    }
