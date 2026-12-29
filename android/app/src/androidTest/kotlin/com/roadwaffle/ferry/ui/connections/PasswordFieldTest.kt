package com.roadwaffle.ferry.ui.connections

import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import com.roadwaffle.ferry.R
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test

/** What an accessibility service is told about a password: how long it is, and nothing else. */
class PasswordFieldTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun aPasswordIsBulletsToAnAccessibilityService() {
        var typed = ""
        compose.setContent { PasswordField(R.string.form_password, "") { typed = it } }
        compose.onNode(hasSetTextAction()).performTextInput(SECRET)
        compose.waitForIdle()

        // UI Automator reads the same tree as a screen reader.
        val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
        assertNotNull(device.wait(Until.findObject(By.text("\u2022".repeat(SECRET.length))), 10_000))
        assertFalse(device.hasObject(By.textContains(SECRET)))
        assertEquals("what is typed still arrives", SECRET, typed)
    }

    private companion object {
        const val SECRET = "made-up-word"
    }
}
