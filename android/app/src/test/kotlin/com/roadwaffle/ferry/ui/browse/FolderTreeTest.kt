package com.roadwaffle.ferry.ui.browse

import com.roadwaffle.ferry.runtime.CoreFixture
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Folders that open in place: what is listed, when, and how it stands. */
class FolderTreeTest : CoreFixture() {
    private suspend fun folder(): FolderModel {
        val model = FolderModel(core, events, places.phone().id, "Top")
        withTimeout(30.seconds) { model.state.first { it.loaded && it.items.isNotEmpty() && !it.refreshing } }
        return model
    }

    private fun make(vararg files: String) =
        files.forEach {
            File(storage.root, "Top/$it").apply {
                parentFile?.mkdirs()
                writeText(it)
            }
        }

    /** Every line, set in by its depth; a folder that is open ends in `/`. */
    private fun FolderModel.drawn() =
        tree.state.value.lines(state.value.items).map {
            "  ".repeat(it.depth) +
                when (it) {
                    is TreeLine.Item -> it.item.name + if (it.open) "/" else ""
                    is TreeLine.More -> "+${it.left}"
                    is TreeLine.Failed -> "!"
                    is TreeLine.Empty -> "-"
                }
        }

    private suspend fun FolderModel.until(vararg lines: String) =
        try {
            withTimeout(30.seconds) { tree.state.first { drawn() == lines.toList() } }
        } catch (_: kotlinx.coroutines.TimeoutCancellationException) {
            assertEquals(lines.toList(), drawn())
        }

    @Test
    fun `a folder opens in its place, and what was open in it is closed with it`() =
        runBlocking<Unit> {
            make("b/in/deep.txt", "b/x.txt", "a.txt")
            File(storage.root, "Top/b/none").mkdirs()
            val model = folder()
            model.tree.open("Top/b")
            model.until("b/", "  in", "  none", "  x.txt", "a.txt")
            model.tree.open("Top/b/in")
            model.tree.open("Top/b/none")
            model.until("b/", "  in/", "    deep.txt", "  none/", "    -", "  x.txt", "a.txt")
            assertNotNull(
                model.tree.state.value
                    .folder("Top/b/in"),
            )
            model.tree.toggle("Top/b")
            model.until("b", "a.txt")
            model.tree.toggle("Top/b")
            model.until("b/", "  in", "  none", "  x.txt", "a.txt")
        }

    @Test
    fun `a large folder comes in parts, and stays as long as it was`() =
        runBlocking<Unit> {
            make(*Array(450) { "big/%03d.txt".format(it) })
            val model = folder()

            suspend fun until(
                shown: Int,
                left: Int,
            ) = withTimeout(30.seconds) {
                model.tree.state.first {
                    val big = it.open["Top/big"]
                    big?.items?.size == shown && big.left == left && !big.loading
                }
            }
            model.tree.open("Top/big")
            until(200, 250)
            assertEquals("  +250", model.drawn().last())
            model.tree.more("Top/big")
            until(400, 50)
            model.tree.reload(uniffi.ferry_ffi.BrowseMode.REFRESH)
            until(400, 50)
            model.tree.more("Top/big")
            until(450, 0)
            assertEquals("  449.txt", model.drawn().last())
        }

    @Test
    fun `it follows the order and the hidden files of the folder on screen`() =
        runBlocking<Unit> {
            make("b/1.txt", "b/2.txt", "b/.secret")
            core.setShowHidden(places.phone().id, false)
            val model = folder()
            model.tree.open("Top/b")
            model.until("b/", "  1.txt", "  2.txt")
            val sort =
                model.state.value.view!!
                    .sort
            model.setSort(sort.copy(descending = true))
            model.until("b/", "  2.txt", "  1.txt")
            model.setShowHidden(true)
            model.until("b/", "  2.txt", "  1.txt", "  .secret")
        }

    @Test
    fun `a folder that went away closes, and the rest stands`() =
        runBlocking<Unit> {
            make("a/in/1.txt", "b/2.txt")
            val model = folder()
            model.tree.open("Top/a")
            model.tree.open("Top/b")
            model.until("a/", "  in", "b/", "  2.txt")
            model.tree.open("Top/a/in")
            model.until("a/", "  in/", "    1.txt", "b/", "  2.txt")
            assertTrue(File(storage.root, "Top/a/in").deleteRecursively())
            model.refresh()
            model.until("a/", "  -", "b/", "  2.txt")
        }
}
