package com.roadwaffle.ferry.runtime

import android.app.UiModeManager
import com.roadwaffle.ferry.ui.browse.FolderModel
import com.roadwaffle.ferry.ui.settings.THEMES
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.NoticeKind
import uniffi.ferry_ffi.ViewKind
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** The settings a screen shows are the core's, and each does what it says. */
class SettingsStoreTest : CoreFixture() {
    private val settings by lazy { SettingsStore(core, events, scope).also { it.begin() } }

    private suspend fun until(what: (SettingsState) -> Boolean) = withTimeout(30.seconds) { settings.state.first(what) }

    @Test
    fun `a change made anywhere is seen, and one the core refuses is taken back`() =
        runBlocking {
            assertEquals("system", until { it.loaded }.text(Keys.THEME))
            core.setSettingText(Keys.THEME, "dark")
            until { it.text(Keys.THEME) == "dark" }
            settings.set(Keys.SHOW_HIDDEN, "false")
            assertFalse(core.settingBool(Keys.SHOW_HIDDEN))
            try {
                settings.set(Keys.RECENT_FILES, "\"many\"")
                fail("a word was taken for a number")
            } catch (_: FerryException) {
                assertEquals("20", until { it.values[Keys.RECENT_FILES] == "20" }.values[Keys.RECENT_FILES])
            }
        }

    @Test
    fun `a name is kept as it is written, and is filled in only where there is none`() =
        runBlocking {
            assertNull(until { it.loaded }.text(Keys.DEVICE_NAME))
            settings.fill(Keys.DEVICE_NAME, "Google Pixel 9")
            until { it.text(Keys.DEVICE_NAME) == "Google Pixel 9" }
            val own = "Anna’s \"Fold\" \\ 7"
            settings.setText(Keys.DEVICE_NAME, own)
            settings.fill(Keys.DEVICE_NAME, "Google Pixel 9")
            assertEquals(own, core.settingText(Keys.DEVICE_NAME))
            assertEquals(own, settings.state.value.text(Keys.DEVICE_NAME))
        }

    @Test
    fun `the copy kept beside another is named after this device`() =
        runBlocking {
            settings.setText(Keys.DEVICE_NAME, "Blue Phone")
            val photos = File(storage.root, "Photos").apply { mkdirs() }
            File(photos, "a.txt").writeText("full")
            val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)
            // An empty file never replaces a full one: Ferry asks.
            File(photos, "a.txt").writeText("")
            syncs.run(id)
            val conflict =
                withTimeout(30.seconds) {
                    syncs.state.first { state -> state.sync(id)?.openConflicts == 1uL }
                    core.conflicts(id, openOnly = true, after = null, limit = 1u).conflicts.single()
                }
            assertTrue(core.resolveConflict(conflict.id, ConflictChoice.KEEP_BOTH))
            val names = File(storage.root, "Ferry/Photos").list().orEmpty().toList()
            assertTrue("$names", names.any { it.startsWith("a (conflict, Blue Phone, ") })
        }

    @Test
    fun `recents are as many as is chosen, and none when they are off`() =
        runBlocking {
            val phone = places.phone().id
            repeat(7) { File(storage.root, "$it.txt").writeText("$it") }
            repeat(7) { core.noteRecent(phone, "$it.txt", isFolder = false) }
            assertEquals(7, settings.recents(null, 150u).size)
            settings.set(Keys.RECENT_FILES, "5")
            assertEquals("before another is opened", 5, settings.recents(null, 150u).size)
            settings.set(Keys.RECENTS, "false")
            core.noteRecent(phone, "new.txt", isFolder = false)
            assertTrue(settings.recents(null, 150u).isEmpty())
            settings.set(Keys.RECENTS, "true")
            assertFalse("noted while off", settings.recents(null, 150u).any { it.path == "new.txt" })
        }

    @Test
    fun `an open folder follows what folders start with, unless it has a view of its own`() =
        runBlocking {
            listOf("One", "Two").forEach { File(storage.root, "$it/In").mkdirs() }
            val phone = places.phone().id
            val (one, two) = listOf("One", "Two").map { FolderModel(core, events, phone, it) }

            suspend fun FolderModel.seen(kind: ViewKind) =
                withTimeout(30.seconds) { state.first { it.view?.view == kind && !it.refreshing } }
            two.setView(two.seen(ViewKind.LIST).view!!.copy(view = ViewKind.ICONS))
            one.seen(ViewKind.LIST)
            settings.set(Keys.DEFAULT_VIEW, "\"icons\"")
            one.seen(ViewKind.ICONS)
            settings.set(Keys.DEFAULT_VIEW, "\"list\"")
            one.seen(ViewKind.LIST)
            two.seen(ViewKind.ICONS)
            Unit
        }

    @Test
    fun `every switch of the notifications is one of the core's, and every notice has one`() =
        runBlocking {
            val known = until { it.loaded }.values
            Told.entries.forEach { assertTrue(it.setting, known[it.setting] in listOf("true", "false")) }
            assertEquals(listOf(Told.FINISHED), Told.entries.filter { known[it.setting] == "false" })
            assertEquals(Told.entries.toSet(), NoticeKind.entries.map { Told.of(it) }.toSet())
            assertEquals(Told.CONFLICT, Told.of(NoticeKind.REPO_ATTENTION, "git.conflict.merges"))
            assertEquals(Told.FAILED, Told.of(NoticeKind.REPO_ATTENTION, "git.auth"))
        }

    @Test
    fun `a device is called what its maker calls it`() {
        assertEquals("Google Pixel 9", modelName("Google", "Pixel 9"))
        assertEquals("Samsung SM-F966B", modelName("samsung", "SM-F966B"))
        assertEquals("OnePlus 13", modelName("OnePlus", "OnePlus 13"))
        assertEquals("sdk", modelName("unknown", "sdk"))
    }

    @Test
    fun `each theme is one of Android's`() {
        val modes = THEMES.associate { (name, _) -> name to nightMode(name) }
        assertEquals(UiModeManager.MODE_NIGHT_NO, modes["light"])
        assertEquals(UiModeManager.MODE_NIGHT_YES, modes["dark"])
        assertEquals(UiModeManager.MODE_NIGHT_AUTO, modes["system"])
    }
}
