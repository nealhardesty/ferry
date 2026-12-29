package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Making a sync and running it by hand. */
class CoreTest : CoreFixture() {
    @Test
    fun `the phone is one location, made once, and only when it is allowed`() =
        runBlocking {
            val phone = places.phone()
            assertEquals(phone.id, places.phone().id)
            assertEquals(listOf("This Phone"), core.locations().map { it.name })
            assertTrue(places.isWholePhone(phone))
            assertFalse(places.isHiddenFromOthers(phone))
        }

    @Test
    fun `three taps make a sync that copies, both ways, and says so`() =
        runBlocking {
            val photos = File(storage.root, "Photos").apply { mkdirs() }
            File(photos, "one.txt").writeText("one")
            val phone = places.phone()

            val id = newSync(SyncFolder.Existing(phone.id, "Photos"), SyncFolder.New(hidden = false))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)

            val copy = File(storage.root, "Ferry/Photos")
            assertEquals("one", File(copy, "one.txt").readText())
            assertEquals(
                "Photos",
                syncs.state.value
                    .sync(id)!!
                    .sync.settings.name,
            )

            File(copy, "two.txt").writeText("two")
            syncs.run(id)
            withTimeout(30.seconds) { while (!File(photos, "two.txt").exists()) kotlinx.coroutines.delay(20) }
            assertEquals("two", File(photos, "two.txt").readText())
        }

    @Test
    fun `a new folder is new, whatever an old one of that name still holds`() =
        runBlocking {
            File(storage.root, "Photos").mkdirs()
            File(storage.root, "Photos/one.txt").writeText("one")
            val old = File(storage.root, "Ferry/Photos").apply { mkdirs() }
            File(old, "left.txt").writeText("left behind")
            val phone = places.phone()

            val id = newSync(SyncFolder.Existing(phone.id, "Photos"), SyncFolder.New(hidden = false))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)

            assertEquals("one", File(storage.root, "Ferry/Photos 2/one.txt").readText())
            assertEquals(listOf("left.txt"), old.list()?.toList())
            assertFalse(File(storage.root, "Photos/left.txt").exists())
        }

    @Test
    fun `a hidden folder is Ferry's alone and is named after the sync`() =
        runBlocking {
            File(storage.root, "Notes").mkdirs()
            File(storage.root, "Notes/a.txt").writeText("a")
            val phone = places.phone()
            val id = newSync(SyncFolder.Existing(phone.id, "Notes"), SyncFolder.New(hidden = true))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)
            assertEquals("a", File(folders.hidden, "Notes/a.txt").readText())
            val hidden = core.locations().single { places.isHiddenFromOthers(it) }
            assertEquals("Notes (Hidden from Other Apps)", hidden.name)
        }
}
