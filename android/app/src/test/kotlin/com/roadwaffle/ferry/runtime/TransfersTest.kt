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

    /** One that stands at its question, as a long copy would be under way. */
    private suspend fun asked(): TransfersState {
        val phone = places.phone().id
        file("From/a.txt", "new")
        file("To/a.txt", "old")
        transfers.copy(Selection(phone, listOf("From/a.txt")), phone, "To")
        return withTimeout(60.seconds) { transfers.state.first { it.question != null } }
    }

    @Test
    fun `one that is paused can be canceled, and then taken out of the list`() =
        runBlocking {
            val id = asked().active.single().id
            transfers.pause(id)
            val paused =
                withTimeout(60.seconds) { transfers.state.first { it.jobs.single().state == TransferState.PAUSED } }
            assertEquals("it is not over", 1, paused.open.size)
            transfers.stop(id)
            val over = over().jobs.single()
            assertEquals(TransferState.CANCELLED, over.state)
            transfers.remove(over)
            assertTrue(
                transfers.state.value.jobs
                    .isEmpty(),
            )
            assertEquals("old", File(storage.root, "To/a.txt").readText())
            assertEquals(null, transfers.problem.value)
        }

    @Test
    fun `a question can wait, and is asked again`() =
        runBlocking {
            val question = asked().question!!
            transfers.putOff(question)
            assertEquals(setOf(question.key), transfers.later.value)
            assertEquals(
                "it still needs its answer",
                question.key,
                transfers.state.value.question
                    ?.key,
            )
            transfers.askAgain(question)
            assertTrue(transfers.later.value.isEmpty())
            transfers.answer(question, ClashChoice.SKIP, forAll = false)
            over()
            assertEquals("old", File(storage.root, "To/a.txt").readText())
        }

    @Test
    fun `what could not be copied is listed with its reason`() =
        runBlocking {
            val phone = places.phone().id
            file("From/a.txt", "a")
            transfers.copy(Selection(phone, listOf("From/gone.txt")), phone, "From")
            val job = over().jobs.single()
            val failures = transfers.report(job.id)!!.failures
            assertEquals(listOf("From/gone.txt"), failures.map { it.path })
        }

    @Test
    fun `what cannot be done to a transfer is said, and a delete that was not begun is not done`() =
        runBlocking {
            transfers.reload()
            transfers.pause(4711)
            assertTrue(transfers.problem.value != null)
            transfers.problemSeen()
            assertFalse(transfers.delete(Selection(4711, listOf("a.txt"))))
            assertTrue(transfers.problem.value != null)
        }

    @Test
    fun `what is under way for a moment is not announced, and what lasts is`() =
        runBlocking<Unit> {
            asked()
            assertFalse(transfers.showing.value)
            withTimeout(10.seconds) { transfers.showing.first { it } }
            transfers.stop(
                transfers.state.value.active
                    .single()
                    .id,
            )
            withTimeout(10.seconds) { transfers.showing.first { !it } }
        }

    @Test
    fun `what another app gave waits for a place through a restart, and what was cut off does not`() =
        runBlocking {
            val waiting = File(inbox, "wait-one/photo.jpg").apply { parentFile!!.mkdirs() }.apply { writeText("x") }
            val half = File(inbox, "wait-two/film.mp4").apply { parentFile!!.mkdirs() }.apply { writeText("x") }
            File(half.parentFile, ".unfinished").createNewFile()
            val old = File(inbox, "done/old.txt").apply { parentFile!!.mkdirs() }.apply { writeText("x") }
            transfers.reload()
            withTimeout(10.seconds) { while (old.exists()) kotlinx.coroutines.delay(20) }
            assertTrue(waiting.exists())
            assertFalse(half.exists())
            val parcel = Inbox.pending.value.single { it.folder == waiting.parentFile }
            // A place that is not there: it waits on.
            assertTrue(runCatching { Inbox.send(parcel) { error("no") } }.isFailure)
            assertTrue(waiting.exists() && parcel in Inbox.pending.value)

            val phone = places.phone().id
            File(storage.root, "To").mkdirs()
            Inbox.send(parcel) { transfers.bringIn(it, phone, "To") }
            over()
            assertEquals("x", File(storage.root, "To/photo.jpg").readText())
            assertFalse(parcel in Inbox.pending.value)
        }

    @Test
    fun `a search looks in the folder or everywhere, and for hidden files where they are shown`() =
        runBlocking {
            val phone = places.phone().id
            file("Trips/beach.jpg", "x")
            file("beach.txt", "x")
            file("Trips/.beach", "x")
            val model = SearchModel(core, phone, "Trips", includeHidden = true)
            model.setQuery("beach")

            suspend fun found(count: Int) =
                withTimeout(60.seconds) { model.state.first { !it.searching && it.found.size == count } }
                    .found
                    .map { it.path }
                    .toSet()
            assertEquals(setOf("Trips/beach.jpg", "Trips/.beach"), found(2))
            model.setEverywhere(true)
            assertEquals(setOf("Trips/beach.jpg", "Trips/.beach", "beach.txt"), found(3))
            assertEquals("beach", model.state.value.query)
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
