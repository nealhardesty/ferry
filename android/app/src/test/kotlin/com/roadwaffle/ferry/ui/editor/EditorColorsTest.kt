package com.roadwaffle.ferry.ui.editor

import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import com.roadwaffle.ferry.ui.editor.color.Ink
import org.junit.Assert.assertTrue
import org.junit.Test

class EditorColorsTest {
    private fun contrast(
        one: Color,
        two: Color,
    ): Float {
        val (dark, light) = listOf(one.luminance(), two.luminance()).sorted()
        return (light + 0.05f) / (dark + 0.05f)
    }

    @Test(timeout = 30_000)
    fun `every ink can be read on the page and on the marked line`() {
        for ((isDark, scheme) in listOf(false to lightColorScheme(), true to darkColorScheme())) {
            for (ground in listOf(scheme.surface, scheme.surfaceContainer)) {
                for (ink in Ink.entries) {
                    val color = ink.color(isDark) ?: continue
                    val has = contrast(color, ground)
                    assertTrue("$ink, dark $isDark: $has", has >= 4.5f)
                }
            }
        }
    }
}
