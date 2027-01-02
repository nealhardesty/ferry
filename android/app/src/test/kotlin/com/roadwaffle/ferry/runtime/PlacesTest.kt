package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.ferry_ffi.LocationKind
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.RunProgress
import uniffi.ferry_ffi.VaultRecord
import uniffi.ferry_ffi.VaultStatus
import java.io.File

class PlacesTest {
    @get:Rule val temporary = TemporaryFolder()

    @Test
    fun `a folder's name holds nothing a phone cannot store`() {
        assertEquals("a-b-c", FolderNames.safe("a/b:c"))
        assertEquals("name", FolderNames.safe(" name. "))
        assertEquals("Sync", FolderNames.safe("  "))
    }

    @Test
    fun `a taken name gets a number`() {
        val taken = setOf("Photos", "Photos 2")
        assertEquals("Photos 3", FolderNames.free("Photos") { it in taken })
        assertEquals("Music", FolderNames.free("Music") { it in taken })
    }

    @Test
    fun `nothing opens in a locked vault, on a card that is out or in a place that was taken out`() {
        fun place(
            id: Long,
            within: Long? = null,
        ) = LocationRecord(
            id,
            "",
            LocationKind.DEVICE,
            null,
            "",
            null,
            false,
            null,
            null,
            0,
            0,
            parentLocationId = within,
        )

        fun state(unlocked: Boolean) =
            PlacesState(
                all = listOf(place(1), place(2), place(3, within = 2), place(4)),
                vaults =
                    listOf(
                        VaultStatus(
                            VaultRecord(1, "", 1, 2, null, keepPassword = false, unattended = false, 0, 0),
                            unlocked,
                            null,
                            null,
                            null,
                            null,
                            0u,
                            unaudited = false,
                        ),
                    ),
                away = setOf(4),
            )
        assertEquals(listOf(1L), (1L..5L).filter(state(unlocked = false)::canOpen))
        assertEquals(listOf(1L, 2L, 3L), (1L..5L).filter(state(unlocked = true)::canOpen))
    }

    @Test
    fun `a new, an edited and a removed file each change a folder's trace, and Ferry's trash does not`() {
        val folder = temporary.newFolder()
        val traces = mutableListOf(folderTrace(folder, 10))
        val file = File(folder, "Deep/a.txt").apply { parentFile!!.mkdirs() }
        file.writeText("one")
        traces += folderTrace(folder, 10)
        file.writeText("three")
        traces += folderTrace(folder, 10)
        file.setLastModified(1_000_000)
        traces += folderTrace(folder, 10)
        file.renameTo(File(folder, "Deep/b.txt"))
        traces += folderTrace(folder, 10)
        assertEquals("each one differs", traces.size, traces.toSet().size)

        File(folder, ".sync-trash/x.txt").apply { parentFile!!.mkdirs() }.writeText("x")
        assertEquals(traces.last(), folderTrace(folder, 10))
        assertNull("too many files", folderTrace(folder, 0))
        assertNull("no folder", folderTrace(File(folder, "none"), 10))
    }

    @Test
    fun `progress never goes back, and there is none before the plan`() {
        fun progress(
            waiting: ULong,
            done: ULong,
            bytes: ULong,
            total: ULong,
        ) = RunProgress(waiting, 0u, done, 0u, 0u, total, bytes)
        val start = LiveRun(1)
        assertNull(start.with(progress(0u, 0u, 0u, 0u)).fraction)
        val half = start.with(progress(2u, 2u, 50u, 100u))
        assertEquals(0.5f, half.fraction)
        // The core counts what has not been started, and the person is told of how many.
        assertEquals(2uL to 4uL, half.done to half.total)
        // The second folder's plan arrives and there is more to do.
        assertEquals(0.5f, half.with(progress(6u, 2u, 50u, 400u)).fraction)
        assertEquals(1f, half.with(progress(0u, 4u, 500u, 100u)).fraction)
        // Nothing but empty files, and the last one under way or done.
        assertEquals(0.5f, start.with(RunProgress(0u, 1u, 1u, 0u, 0u, 0u, 0u)).fraction)
        assertEquals(1f, start.with(progress(0u, 2u, 0u, 0u)).fraction)
    }
}
