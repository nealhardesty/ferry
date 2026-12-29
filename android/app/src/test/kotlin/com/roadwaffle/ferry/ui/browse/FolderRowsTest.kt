package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.BrowseItem
import uniffi.ferry_ffi.ItemMark
import uniffi.ferry_ffi.ItemPlace
import uniffi.ferry_ffi.RunTrigger
import java.io.File
import kotlin.time.Duration.Companion.seconds

class FolderRowsTest : CoreFixture() {
    private suspend fun rows(
        location: Long,
        path: String,
        enough: (List<BrowseItem>) -> Boolean,
    ): List<BrowseItem> {
        core.setShowHidden(location, true)
        val model = FolderModel(core, events, location, path)
        return withTimeout(30.seconds) { model.state.first { it.loaded && it.showHidden && enough(it.items) } }.items
    }

    @Test
    fun `a sync's own trash is not listed, with hidden files shown too`() =
        runBlocking {
            val one = File(storage.root, "One").apply { mkdirs() }
            repeat(9) { File(one, "$it.txt").writeText("$it") }
            val phone = places.phone().id
            val id = newSync(SyncFolder.Existing(phone, "One"), SyncFolder.New(hidden = false))
            core.startSync(id, RunTrigger.MANUAL).wait()
            File(one, "1.txt").delete()
            File(one, ".profile").writeText("hidden, and somebody's own")
            core.startSync(id, RunTrigger.MANUAL).wait()
            assertTrue(File(storage.root, "Ferry/One/.sync-trash").isDirectory)
            val names = rows(phone, "Ferry/One") { it.isNotEmpty() }.map { it.name }
            assertTrue(".profile" in names)
            assertTrue("$names", names.none { it.startsWith(".sync-trash") })
        }

    @Test
    fun `what is not on this device opens from the folder it is synced from`() =
        runBlocking {
            File(storage.root, "One").mkdirs()
            listOf("a.txt", "big.txt").forEach { File(storage.root, "One/$it").writeText(it) }
            val phone = places.phone().id
            val id = newSync(SyncFolder.Existing(phone, "One"), SyncFolder.New(hidden = false))
            core.startSync(id, RunTrigger.MANUAL).wait()
            val pair = core.sync(id).targets.single()
            core.exclude(id, pair.pairId, "big.txt", isFolder = false, removeCopies = true)
            core.startSync(id, RunTrigger.MANUAL).wait()
            val rows = rows(pair.locationId, "") { rows -> rows.any { it.source != null } }.associateBy { it.name }
            val away = rows.getValue("big.txt")
            assertEquals(ItemMark.NOT_ON_THIS_DEVICE, away.mark)
            assertEquals(
                ItemPlace(
                    core
                        .sync(id)
                        .sync.settings.hubLocationId,
                    "big.txt",
                ),
                away.opensFrom,
            )
            val here = rows.getValue("a.txt")
            assertEquals(ItemPlace(pair.locationId, "a.txt"), here.opensFrom)
            // The menus and the selection leave out whatever would read a damaged file.
            assertTrue(here.isReadable)
            assertFalse(here.copy(isDamaged = true).isReadable)
        }
}
