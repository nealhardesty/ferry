package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.browse.SearchModel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ClashChoice
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.TransferState
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Copies, moves, deletes and files from other apps, over the real core. */
class TransfersTest : CoreFixture() {
    private val inbox by lazy { File(storage.root.parentFile, "inbox") }
    private val transfers by lazy { Transfers(core, events, scope, inbox).also { it.begin() } }

    private suspend fun over(): TransfersState =
        withTimeout(60.seconds) { transfers.state.first { it.jobs.isNotEmpty() && it.jobs.all { job -> job.isOver } } }

    private fun file(
        path: String,
        text: String,
    ) = File(storage.root, path).apply {
        parentFile!!.mkdirs()
        writeText(text)
    }

    @Test
    fun `a selection is copied, then moved, then deleted, and nothing else is touched`() =
        runBlocking {
            val phone = places.phone().id
            file("From/a.txt", "a")
            file("From/Deep/b.txt", "b")
            file("From/stays.txt", "stays")
            File(storage.root, "To").mkdirs()
            val picked = Selection(phone, listOf("From/a.txt", "From/Deep"))
            transfers.copy(picked, phone, "To")
            assertEquals(TransferState.DONE, over().jobs.single().state)
            assertEquals("b", File(storage.root, "To/Deep/b.txt").readText())
            assertTrue(File(storage.root, "From/a.txt").exists())

            File(storage.root, "Third").mkdirs()
            transfers.move(Selection(phone, listOf("To/a.txt")), phone, "Third")
            over()
            assertEquals("a", File(storage.root, "Third/a.txt").readText())
            assertFalse(File(storage.root, "To/a.txt").exists())

            transfers.delete(picked)
            over()
            assertEquals(listOf("stays.txt"), File(storage.root, "From").list()!!.toList())
        }

    @Test
    fun `a copy that fails is told of until somebody looks, and never again`() =
        runBlocking {
            val phone = places.phone().id
            file("From/a.txt", "a")
            transfers.copy(Selection(phone, listOf("From/gone.txt")), phone, "From")
            val now = over()
            assertEquals(TransferState.FAILED, now.jobs.single().state)
            assertEquals(1, now.failedSince(transfers.seen.value).size)
            transfers.see()
            assertTrue(now.failedSince(transfers.seen.value).isEmpty())
            assertEquals("it stays in the list", 1, transfers.state.value.jobs.size)
        }

    @Test
    fun `a copy to a card that is taken out waits for it, and one elsewhere goes on`() =
        runBlocking {
            val phone = places.phone().id
            val card = File(storage.root.parentFile, "card").apply { mkdirs() }
            val other =
                core
                    .addLocation(
                        LocationDraft("Card", null, card.path, null, createFolder = false, probe = true),
                    ).id
            // Both stand still at their question, as a long copy would be under way.
            file("From/a.txt", "a")
            file("To/a.txt", "old")
            File(card, "a.txt").writeText("old")
            val from = Selection(phone, listOf("From/a.txt"))
            transfers.copy(from, other, "")
            transfers.copy(from, phone, "To")
            withTimeout(60.seconds) { transfers.state.first { it.active.size == 2 && it.question != null } }
            transfers.away(setOf(other))
            val now = withTimeout(60.seconds) { transfers.state.first { it.active.size == 1 } }
            assertEquals(phone, now.active.single().destLocationId)
            assertEquals(TransferState.PAUSED, now.jobs.single { it.destLocationId == other }.state)
            assertEquals("old", File(card, "a.txt").readText())
            transfers.away(emptySet())
            withTimeout(60.seconds) { transfers.state.first { it.active.size == 2 } }
            assertEquals("old", File(card, "a.txt").readText())
        }

    @Test
    fun `a name that is taken is asked about, and what is there stays until the answer`() =
        runBlocking {
            val phone = places.phone().id
            file("From/a.txt", "new")
            val there = file("To/a.txt", "old")
            transfers.copy(Selection(phone, listOf("From/a.txt")), phone, "To")
            val question = withTimeout(60.seconds) { transfers.state.first { it.question != null } }.question!!
            assertEquals("a.txt", question.existing.name)
            assertEquals("old", there.readText())
            transfers.answer(question, ClashChoice.KEEP_BOTH, forAll = false)
            val done = over()
            assertEquals(null, done.question)
            assertEquals("old", there.readText())
            assertEquals(setOf("old", "new"), File(storage.root, "To").listFiles()!!.map { it.readText() }.toSet())
        }

    @Test
    fun `a file from another app is brought in, and Ferry's own copy goes`() =
        runBlocking {
            val phone = places.phone().id
            File(storage.root, "To").mkdirs()
            transfers.reload()
            val given = File(inbox, "one/photo.jpg").apply { parentFile!!.mkdirs() }.apply { writeText("picture") }
            transfers.bringIn(listOf(given), phone, "To")
            over()
            assertEquals("picture", File(storage.root, "To/photo.jpg").readText())
            withTimeout(10.seconds) { while (given.exists()) kotlinx.coroutines.delay(20) }
        }

    @Test
    fun `a search finds names at any depth`() =
        runBlocking {
            val phone = places.phone().id
            file("Trips/2026/beach.jpg", "x")
            file("Trips/list.txt", "x")
            val model = SearchModel(core, phone, "")
            model.setQuery("BEACH")
            val found = withTimeout(60.seconds) { model.state.first { it.found.isNotEmpty() && !it.searching } }
            assertEquals(listOf("Trips/2026/beach.jpg"), found.found.map { it.path })
        }
}
