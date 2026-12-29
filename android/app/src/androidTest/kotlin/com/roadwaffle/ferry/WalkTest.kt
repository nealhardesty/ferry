package com.roadwaffle.ferry

import android.os.Environment
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import com.roadwaffle.ferry.runtime.CoreState
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.ui.common.needsAsking
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import uniffi.ferry_ffi.ListRequest
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.SortKey
import java.io.File
import java.util.regex.Pattern

/**
 * The first minutes with Ferry, as a person has them, on a fresh install:
 * allow files, add a server, sync a folder, change it, close Ferry, open it
 * again. `make android-walk` runs the steps in order, each in a process of
 * its own, so that the restart between them is a real one.
 *
 * The server is the Samba container of `make stores-up` (its made-up account
 * is in scripts/stores/compose.yml), which an emulator reaches at 10.0.2.2.
 */
@OptIn(ExperimentalTestApi::class)
class WalkTest {
    @get:Rule val app = createAndroidComposeRule<MainActivity>()

    private val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())

    // The folder's name on the server and on the phone: the script makes one for each walk.
    private val name = InstrumentationRegistry.getArguments().getString("walk").orEmpty()
    private val onPhone = File(Environment.getExternalStorageDirectory(), "Ferry/$name")

    @Before
    fun onlyInOrder() = assumeTrue("SKIPPED: this is one walk in steps. Run make android-walk.", name.isNotEmpty())

    @Test
    fun step1_firstSync() =
        step {
            // All Files Access, on the system's own page.
            see(hasTestTag("allow-files"))
            app.onNodeWithTag("allow-files").performClick()
            system(By.text("Allow access to manage all files")).click()
            device.wait(Until.hasObject(By.checked(true)), WAIT_MS)
            device.pressBack()
            see(hasText("This Phone"))

            // The server, and Android 17's question about the local network.
            press("Add Location")
            tap("Windows or NAS Share (SMB)")
            type("Address", HOST)
            type("Port", PORT)
            type("User name", "ferry")
            type("Password", "ferry-test-secret")
            app.onNode(hasText("One Share")).performScrollTo().performClick()
            type("Share", "ferry")
            type("Name", SERVER)
            val asks = needsAsking(app.activity)
            app.onNodeWithTag("add").performScrollTo().performClick()
            if (asks) {
                tap("Allow")
                system(By.res(Pattern.compile(".*:id/permission_allow_button"))).click()
            }
            see(hasTestTag("folder") or hasText("This folder is empty"))

            // A folder there, with two files in it.
            press("New Folder")
            see(hasTestTag("name"))
            app.onNodeWithTag("name").performTextInput(name)
            app.onNode(hasText("New Folder") and hasClickAction()).performClick()
            see(hasText(name))
            runBlocking {
                put("server.txt", "from the server")
                ferry().core.createFolder(server(), "$name/Sub")
                put("Sub/deep.txt", "deep")
            }
            tap(name)
            see(hasText("server.txt"))

            // New Sync, and the first run, which asks nothing.
            // The folder's own button, at the top, and not one of its rows'.
            app.onNode(hasContentDescription("More") and hasAnyAncestor(hasTestTag("folder")).not()).performClick()
            tap("Sync This Folder…")
            tap("A New Folder on This Phone")
            see(hasTestTag("start"))
            app.onNodeWithTag("start").performClick()
            seeStatus("2 to This Phone")
            assertEquals("from the server", File(onPhone, "server.txt").readText())
            assertEquals("deep", File(onPhone, "Sub/deep.txt").readText())

            // A new file and a deleted one, on the phone.
            File(onPhone, "phone.txt").writeText("from the phone")
            assertTrue(File(onPhone, "Sub/deep.txt").delete())
            app.onNodeWithTag("sync-now").performClick()
            seeStatus("1 to trash")
            runBlocking {
                assertTrue("phone.txt" in names(name))
                assertFalse("deep.txt" in names("$name/Sub"))
                val day = names("$name/.sync-trash").single()
                assertEquals(listOf("deep.txt"), names("$name/.sync-trash/$day/Sub"))
                // For the next step: what changes while Ferry is closed.
                put("again.txt", "again")
            }
        }

    @Test
    fun step2_afterARestart() =
        step {
            // Nothing is tapped: opening Ferry syncs, with the password the Keystore kept.
            app.waitUntil(WAIT_MS) { File(onPhone, "again.txt").isFile }
            assertEquals("again", File(onPhone, "again.txt").readText())
            tap("Syncs")
            see(hasText(name))
            see(hasText("Up to date", substring = true))
        }

    @Test
    fun step3_cleanUp() =
        runBlocking {
            val here = ferry().core.locations().firstOrNull { it.name == SERVER }
            if (here != null && name in names("")) {
                ferry()
                    .core
                    .delete(here.id, name, recursive = true)
                    .wait()
            }
            onPhone.deleteRecursively()
            Unit
        }

    /** The screen as it was when a step failed: afterwards the app is gone. */
    private fun step(work: () -> Unit) =
        try {
            work()
        } catch (error: Throwable) {
            device.executeShellCommand("screencap -p /sdcard/walk-failed.png")
            throw error
        }

    private suspend fun ferry(): Ferry =
        (app.activity.application as FerryApplication)
            .runtime.state
            .filterIsInstance<CoreState.Ready>()
            .first()
            .ferry

    private suspend fun server(): Long =
        ferry()
            .core
            .locations()
            .first { it.kind == LocationKind.REMOTE && it.name == SERVER }
            .id

    private suspend fun names(path: String): List<String> =
        ferry()
            .core
            .list(server(), path, ListRequest(sort = SortKey.NAME))
            .entries
            .map { it.name }

    private suspend fun put(
        path: String,
        text: String,
    ) {
        val local = File.createTempFile("walk", ".txt", app.activity.cacheDir).apply { writeText(text) }
        ferry()
            .core
            .upload(local.path, server(), "$name/$path", overwrite = false)
            .wait()
        local.delete()
    }

    private fun see(what: SemanticsMatcher) = app.waitUntilAtLeastOneExists(what, WAIT_MS)

    private fun seeStatus(words: String) = see(hasText(words, substring = true) and hasTestTag("status"))

    private fun tap(text: String) {
        see(hasText(text))
        app.onNode(hasText(text)).performClick()
    }

    private fun press(description: String) {
        see(hasContentDescription(description))
        app.onNode(hasContentDescription(description)).performClick()
    }

    private fun type(
        label: String,
        text: String,
    ) = app.onNode(hasSetTextAction() and hasText(label)).performScrollTo().performTextReplacement(text)

    private fun system(what: BySelector) =
        checkNotNull(device.wait(Until.findObject(what), WAIT_MS)) { "The system never showed $what" }

    private companion object {
        const val HOST = "10.0.2.2"
        const val PORT = "11445"
        const val SERVER = "Test Server"
        const val WAIT_MS = 60_000L
    }
}
