package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.CoreFixture
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowsePage
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.Event
import java.io.File

/** Show in Folder: the folder finds the file, wherever in its list it is (SPEC §16.2). */
class SightTest : CoreFixture() {
    /** A folder of the phone, whose switch for hidden files is off. */
    private fun folder(vararg names: String): FolderModel {
        val made = File(storage.root, "Box").apply { mkdirs() }
        names.forEach { File(made, it).writeText(it) }
        val phone = runBlocking { places.phone().id.also { core.setShowHidden(it, false) } }
        return FolderModel(core, events, phone, "Box")
    }

    private suspend fun FolderModel.until(what: (FolderState) -> Boolean) = withTimeout(20_000) { state.first(what) }

    @Test
    fun `a file is marked until something is opened`() =
        runBlocking {
            val model = folder("a.txt", "b.txt")
            model.bring("Box/b.txt")
            val then = model.until { it.marked != null }
            assertEquals("Box/b.txt", then.sight?.path)
            model.bring("Box/b.txt")
            assertTrue(
                "it comes into sight again",
                model.until { it.marked != null }.sight!!.count > then.sight!!.count,
            )
            model.unmark()
            assertNull(model.state.value.marked)
        }

    @Test
    fun `one behind more than a page is found`() =
        runBlocking {
            val model = folder(*Array(1100) { "%04d.txt".format(it) })
            model.bring("Box/1099.txt")
            assertEquals("Box/1099.txt", model.until { it.marked != null }.marked)
        }

    @Test
    fun `for a hidden one the hidden files are listed, and the switch stays`() =
        runBlocking {
            val model = folder("a.txt", ".secret")
            model.bring("Box/.secret")
            val then = model.until { it.marked != null }
            assertTrue(then.items.any { it.name == ".secret" })
            assertFalse(then.showHidden)
            val again = FolderModel(core, events, places.phone().id, "Box")
            assertTrue(again.until { it.loaded }.items.none { it.name == ".secret" })
        }

    @Test
    fun `a store that answers while the hidden files are still listed does not make one of them gone`() =
        runBlocking {
            folder("a.txt", ".secret").until { it.loaded && !it.refreshing }
            val asked = CompletableDeferred<Unit>()
            val goOn = CompletableDeferred<Unit>()
            val slow =
                object : CoreInterface by core {
                    override suspend fun browse(request: BrowseRequest): BrowsePage {
                        if (request.showHidden == true) {
                            asked.complete(Unit)
                            goOn.await()
                        }
                        return core.browse(request)
                    }
                }
            val said = MutableSharedFlow<Event>()
            val phone = places.phone().id
            val model = FolderModel(slow, said, phone, "Box")
            model.bring("Box/.secret")
            asked.await()
            said.subscriptionCount.first { it > 0 }
            said.emit(Event.ListingRefreshed(phone, "Box", changed = false))
            // The second is taken only when the first has been dealt with.
            said.emit(Event.ListingRefreshed(phone, "Elsewhere", changed = false))
            goOn.complete(Unit)
            val then = model.until { it.marked != null || it.notThere != null }
            assertEquals("Box/.secret", then.marked)
        }

    @Test
    fun `one that is gone is said, and the hidden files are hidden again`() =
        runBlocking {
            val model = folder("a.txt", ".secret")
            model.bring("Box/gone.txt")
            assertEquals("Box/gone.txt", model.until { it.notThere != null }.notThere)
            val then = model.until { now -> now.items.none { it.name == ".secret" } }
            assertNull(then.marked)
        }

    @Test
    fun `one that is only in the list of last time is said to be gone as soon as that is known`() =
        runBlocking {
            folder("a.txt", "b.txt").until { it.items.size == 2 && !it.refreshing }
            File(storage.root, "Box/b.txt").delete()
            // The core does not ask for a list of a moment ago again, so this says that it does.
            val asks =
                object : CoreInterface by core {
                    override suspend fun browse(request: BrowseRequest) =
                        core.browse(request).copy(refreshing = request.mode == BrowseMode.CACHE_THEN_REFRESH)
                }
            val phone = places.phone().id
            val said = MutableSharedFlow<Event>()
            val model = FolderModel(asks, said, phone, "Box")
            model.bring("Box/b.txt")
            model.until { it.marked != null }
            core.browse(BrowseRequest(phone, "Box", null, null, BrowseMode.REFRESH, 0u, 100u))
            said.subscriptionCount.first { it > 0 }
            said.emit(Event.ListingRefreshed(phone, "Box", changed = true))
            assertEquals("Box/b.txt", model.until { it.notThere != null }.notThere)
            assertNull(model.state.value.marked)
        }

    @Test
    fun `the files end the list but for its foot`() {
        // Three lines above, ten files, the foot.
        assertEquals(3, indexOfRow(0, 10, 14))
        assertEquals(12, indexOfRow(9, 10, 14))
    }
}
