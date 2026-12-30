package com.roadwaffle.ferry.ui.syncs

import com.roadwaffle.ferry.runtime.CoreFixture
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConflictChoice
import java.io.File

class ConflictAnswerTest : CoreFixture() {
    @Test
    fun `a version that no trash will hold is asked about, and keeping both never is`() =
        runBlocking {
            File(storage.root, "One").mkdirs()
            val id = newSync(SyncFolder.Existing(places.phone().id, "One"), SyncFolder.New(hidden = true))
            val kept = core.sync(id).sync.settings
            val gone = kept.copy(useTrash = false)
            listOf(ConflictChoice.KEEP_HUB, ConflictChoice.KEEP_TARGET).forEach {
                assertFalse(it.deletesForGood(kept.copy(useTrash = true)))
                assertTrue(it.deletesForGood(gone))
                assertTrue("not known", it.deletesForGood(null))
            }
            assertFalse(ConflictChoice.KEEP_BOTH.deletesForGood(gone))
        }
}
