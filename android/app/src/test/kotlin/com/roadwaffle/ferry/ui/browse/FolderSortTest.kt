package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.CoreFixture
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.BrowseSort
import uniffi.ferry_ffi.BrowseSortKey
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** The order of a folder, over the real core (SPEC §17.4). */
class FolderSortTest : CoreFixture() {
    private val byName = BrowseSort(BrowseSortKey.NAME, descending = false, foldersFirst = true)

    private fun files(folder: String) {
        val at = File(storage.root, folder).apply { mkdirs() }
        File(at, "a.txt").writeText("1")
        File(at, "b.txt").writeText("333")
        File(at, "c.txt").writeText("22")
        File(at, "z").mkdirs()
    }

    private suspend fun open(folder: String) =
        FolderModel(core, events, places.phone().id, folder).also { it.shows("z", "a.txt", "b.txt", "c.txt") }

    private suspend fun FolderModel.shows(vararg names: String) =
        withTimeout(30.seconds) { state.first { state -> state.items.map { it.name } == names.toList() } }

    @Test
    fun `the order in force turns round, and dates and sizes begin with the most`() {
        assertEquals(byName.copy(descending = true), byName.choosing(BrowseSortKey.NAME))
        assertEquals(byName, byName.choosing(BrowseSortKey.NAME).choosing(BrowseSortKey.NAME))
        assertEquals(BrowseSort(BrowseSortKey.SIZE, true, true), byName.choosing(BrowseSortKey.SIZE))
        assertEquals(BrowseSort(BrowseSortKey.DATE, true, true), byName.choosing(BrowseSortKey.DATE))
        assertEquals(BrowseSort(BrowseSortKey.KIND, false, true), byName.choosing(BrowseSortKey.KIND))
    }

    @Test
    fun `two choices one right after the other both count, and only for this folder`() =
        runBlocking {
            files("One")
            files("Two")
            val one = open("One")
            val two = open("Two")
            // As two taps are: the second before the first is kept.
            one.setSort(
                one.state.value.view!!
                    .sort
                    .choosing(BrowseSortKey.SIZE),
            )
            one.setSort(
                one.state.value.view!!
                    .sort
                    .copy(foldersFirst = false),
            )
            one.setSort(
                one.state.value.view!!
                    .sort
                    .choosing(BrowseSortKey.SIZE),
            )
            val bySize = listOf("a.txt", "c.txt", "b.txt")
            val ordered =
                withTimeout(30.seconds) {
                    one.state.first { state -> state.items.map { it.name }.filter { it != "z" } == bySize }
                }
            assertEquals(BrowseSort(BrowseSortKey.SIZE, descending = false, foldersFirst = false), ordered.view!!.sort)

            val again = FolderModel(core, events, places.phone().id, "One")
            val kept = withTimeout(30.seconds) { again.state.first { it.loaded && it.items.isNotEmpty() } }
            assertEquals(ordered.view, kept.view)
            assertEquals(ordered.items.map { it.name }, kept.items.map { it.name })
            assertEquals(
                byName,
                two.state.value.view!!
                    .sort,
            )
        }

    @Test
    fun `the same folder in the other pane follows`() =
        runBlocking {
            files("One")
            val here = open("One")
            val there = open("One")
            here.setSort(byName.choosing(BrowseSortKey.NAME))
            there.shows("z", "c.txt", "b.txt", "a.txt")
            Unit
        }

    @Test
    fun `sorting the top of a location leaves its hidden files as they were`() =
        runBlocking {
            files("One")
            File(storage.root, ".hidden").writeText("x")
            val top = FolderModel(core, events, places.phone().id, "")
            withTimeout(30.seconds) { top.state.first { it.loaded } }
            val other = !top.state.value.showHidden
            top.setShowHidden(other)
            withTimeout(30.seconds) { top.state.first { it.showHidden == other } }
            top.setSort(byName.choosing(BrowseSortKey.NAME))
            delay(1_000)
            val again = FolderModel(core, events, places.phone().id, "")
            val read = withTimeout(30.seconds) { again.state.first { it.loaded } }
            assertEquals(other, read.showHidden)
            assertTrue(read.view!!.sort.descending)
        }

    @Test
    fun `a folder that was sorted still follows its location's switch for hidden files`() =
        runBlocking {
            files("One")
            val one = open("One")
            val other = !one.state.value.showHidden
            one.setSort(byName.choosing(BrowseSortKey.NAME))
            one.shows("z", "c.txt", "b.txt", "a.txt")
            delay(500)
            one.setShowHidden(other)
            withTimeout(30.seconds) { one.state.first { it.showHidden == other } }
            Unit
        }
}
