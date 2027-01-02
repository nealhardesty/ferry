package com.roadwaffle.ferry.ui.editor

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.vaults.VaultsModel
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.newSingleThreadContext
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.SaveMode
import java.io.File
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/** A text from opening to saving, with the real core under it, and everything that can come between. */
@OptIn(DelicateCoroutinesApi::class, ExperimentalCoroutinesApi::class)
class OpenTextTest : CoreFixture() {
    /** In the place of the main thread, which the texts live on. */
    private val main = newSingleThreadContext("main of the texts")
    private lateinit var app: CoroutineScope
    private lateinit var texts: OpenTexts
    private val pane = "one"
    private val other = "other"
    private val phone by lazy { runBlocking { places.phone().id } }
    private val kept get() = File(folders.support, "drafts")

    @Before
    fun launchTexts() = launchFerry()

    @After
    fun end() {
        app.cancel()
        main.close()
    }

    /** As after Ferry was ended: nothing is left but what was written down. */
    private fun launchFerry() {
        app = CoroutineScope(Job() + main)
        texts = OpenTexts(TextFiles(core), Drafts(kept, places.state), places.state, app)
        texts.begin(events)
    }

    private fun file(name: String) = File(storage.root, name)

    private fun on(work: suspend () -> Unit) =
        runBlocking {
            withTimeout(2.minutes) { withContext(main) { work() } }
        }

    private suspend fun until(
        what: String,
        met: () -> Boolean,
    ) {
        repeat(1000) {
            if (met()) return
            delay(20)
        }
        error("never: $what")
    }

    private suspend fun open(
        path: String,
        location: Long = phone,
        reader: Any = pane,
    ): OpenText {
        val text = texts.take(location, path, reader)
        until("$path is read") { text.phase != Phase.Loading }
        return text
    }

    private fun OpenText.type(words: String) {
        val last = content.lineCount - 1
        content.insert(last, content.getColumnCount(last), words)
    }

    private suspend fun OpenText.saved(mode: SaveMode = SaveMode.IF_UNCHANGED) {
        save(mode)
        until("the save is over") { saving != Saving.Running }
    }

    @Test(timeout = 30_000)
    fun `what is typed is written as the file was, byte for byte`() =
        on {
            val before = byteArrayOf(0xFF.toByte(), 0xFE.toByte()) + "One\r\ntwo\r\n".toByteArray(Charsets.UTF_16LE)
            file("a.txt").writeBytes(before)
            val text = open("a.txt")
            assertEquals("One\ntwo\n", text.content.plain())
            assertFalse(text.isDirty)
            text.edit(pane)
            text.type("drei ß\n")
            assertTrue(text.isDirty)
            assertArrayEquals("nothing is written before Save", before, file("a.txt").readBytes())
            text.saved()
            assertEquals(Saving.Idle, text.saving)
            assertFalse(text.isDirty)
            assertEquals(1, text.saves)
            assertArrayEquals(before + "drei ß\r\n".toByteArray(Charsets.UTF_16LE), file("a.txt").readBytes())
            assertEquals("nothing beside it", listOf("a.txt"), storage.root.list()?.toList())
            // The next save knows the file that the last one made.
            text.type("four")
            text.saved()
            assertEquals(Saving.Idle, text.saving)
            assertEquals(2, text.saves)
        }

    @Test(timeout = 30_000)
    fun `what is typed in an empty file is noticed`() =
        on {
            // Its text equals the one that stands there before anything is read.
            file("new.txt").writeText("")
            val text = open("new.txt")
            text.edit(pane)
            text.type("first")
            assertTrue(text.isDirty)
            text.saved()
            assertEquals("first", file("new.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `what is typed after the same text was read again is noticed`() =
        on {
            file("a.txt").writeText("same")
            val text = open("a.txt")
            val before = text.content
            text.load()
            until("it is read again") { text.content !== before }
            text.edit(pane)
            text.type(" and more")
            assertTrue(text.isDirty)
            text.saved()
            assertEquals("same and more", file("a.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `what is typed while the file is read again stays`() =
        on {
            file("a.txt").writeText("old")
            val text = open("a.txt")
            file("a.txt").writeText("theirs, and longer")
            text.load()
            // Reading goes on elsewhere, and this comes between.
            text.edit(pane)
            text.type(" mine")
            delay(1.seconds)
            assertEquals("old mine", text.content.plain())
            assertTrue(text.isDirty)
            text.saved()
            assertEquals(Saving.Changed, text.saving)
            assertEquals("theirs, and longer", file("a.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `a file larger than one piece is read and written whole`() =
        on {
            val line = "0123456789 abcdefghijklmnopqrstuvwxyz äöü\n"
            file("large.txt").writeText(line.repeat(70_000))
            val text = open("large.txt")
            assertEquals(Phase.Whole, text.phase)
            text.edit(pane)
            text.type("end")
            text.saved()
            assertEquals(Saving.Idle, text.saving)
            assertEquals(line.repeat(70_000) + "end", file("large.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `a file above the limit is read in pages and never written`() =
        on {
            file("log.txt").writeText("é".repeat(3 * 1024 * 1024))
            val text = open("log.txt")
            assertEquals(OnlyRead.TOO_LARGE, text.onlyRead)
            assertFalse(text.canEdit)
            val first = text.phase as Phase.Page
            text.turnTo(first.count - 1)
            until("the last page") { (text.phase as? Phase.Page)?.number == first.count - 1 }
            assertTrue(text.content.plain().all { it == 'é' })
            text.edit(pane)
            assertNull(text.pen)
        }

    @Test(timeout = 30_000)
    fun `a file changed underneath is asked about, and both are kept`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            text.edit(pane)
            text.type(" mine")
            file("a.txt").writeText("theirs, and longer")
            text.saved()
            assertEquals(Saving.Changed, text.saving)
            assertEquals("theirs, and longer", file("a.txt").readText())
            assertTrue(text.isDirty)
            text.saved(SaveMode.CONFLICT_COPY)
            assertEquals(Saving.Idle, text.saving)
            assertEquals("theirs, and longer", file("a.txt").readText())
            val copy = storage.root.list()!!.single { it != "a.txt" }
            assertEquals("first mine", file(copy).readText())
            assertEquals(copy, text.savedAs)
            assertEquals("the editor goes on with the copy", copy, text.path)
            text.type("!")
            text.saved()
            assertEquals("first mine!", file(copy).readText())
            assertEquals("theirs, and longer", file("a.txt").readText())
            assertNotSame("the file has its own text again", text, texts.take(phone, "a.txt", other))
        }

    @Test(timeout = 30_000)
    fun `their version is replaced, or mine is given up, only when that is the answer`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            text.edit(pane)
            text.type(" mine")
            file("a.txt").writeText("theirs, and longer")
            text.saved()
            text.answered()
            assertEquals("cancelled, and nothing is lost", "first mine", text.content.plain())
            assertTrue(text.isDirty)
            text.saved()
            assertEquals("asked again", Saving.Changed, text.saving)
            text.saved(SaveMode.OVERWRITE)
            assertEquals("first mine", file("a.txt").readText())

            text.type("?")
            file("a.txt").writeText("theirs once more")
            text.saved()
            text.discardAndReload()
            until("theirs is shown") { text.content.plain() == "theirs once more" }
            assertFalse(text.isDirty)
            assertEquals("theirs once more", file("a.txt").readText())
            assertEquals(1, storage.root.list()?.size)
        }

    @Test(timeout = 30_000)
    fun `a file that was deleted is written again when that is the answer`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            text.edit(pane)
            text.type(" mine")
            file("a.txt").delete()
            text.saved()
            assertEquals(Saving.Gone, text.saving)
            assertFalse(file("a.txt").exists())
            text.saveAgain()
            until("it is saved") { !text.isDirty }
            assertEquals("first mine", file("a.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `a draft is kept a moment after typing and offered after Ferry was ended`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            text.edit(pane)
            text.type(" mine")
            until("a draft") { kept.list().orEmpty().any { it.endsWith(".json") } }
            app.cancel()
            launchFerry()
            assertEquals("a.txt", texts.leftBehind()?.path)
            assertNull("told once", texts.leftBehind())
            val again = open("a.txt")
            until("the offer") { again.offer != null }
            assertFalse(again.offer!!.isOlder)
            assertEquals("the file is shown until it is answered", "first", again.content.plain())
            again.edit(pane)
            assertNull("no typing over what is offered", again.pen)
            again.restore()
            until("it is back") { again.isDirty }
            assertEquals("first mine", again.content.plain())
            assertSame(pane, again.pen)
            again.saved()
            assertEquals("first mine", file("a.txt").readText())
            until("the draft is gone") { kept.list().orEmpty().isEmpty() }
        }

    @Test(timeout = 30_000)
    fun `a draft of an older file is never written over the newer one unasked`() =
        on {
            file("a.txt").writeText("first")
            open("a.txt").apply {
                edit(pane)
                type(" mine")
                keepNow()
            }
            until("a draft") { kept.list().orEmpty().any { it.endsWith(".json") } }
            app.cancel()
            file("a.txt").writeText("theirs, and longer")
            launchFerry()
            val again = open("a.txt")
            until("the offer") { again.offer != null }
            assertTrue(again.offer!!.isOlder)
            again.restore()
            until("it is back") { again.isDirty }
            again.saved()
            assertEquals(Saving.Changed, again.saving)
            assertEquals("theirs, and longer", file("a.txt").readText())
        }

    @Test(timeout = 30_000)
    fun `a draft that is refused is gone, and one of a deleted file is shown`() =
        on {
            file("a.txt").writeText("first")
            open("a.txt").apply {
                edit(pane)
                type(" mine")
                keepNow()
            }
            until("a draft") { kept.list().orEmpty().any { it.endsWith(".json") } }
            app.cancel()
            file("a.txt").delete()
            launchFerry()
            val again = open("a.txt")
            assertEquals(Phase.Whole, again.phase)
            assertTrue(again.isMissing)
            assertEquals("first mine", again.content.plain())
            again.discard()
            until("the draft is gone") { kept.list().orEmpty().isEmpty() }
            file("a.txt").writeText("first")
            app.cancel()
            launchFerry()
            assertNull(open("a.txt").offer)
        }

    @Test(timeout = 30_000)
    fun `two panes have one text, and closing one loses nothing`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt", reader = pane)
            assertSame(text, texts.take(phone, "a.txt", other))
            assertSame(pane, text.holder)
            text.edit(other)
            assertSame(other, text.holder)
            text.type(" mine")
            assertFalse("the other pane still has it", texts.leave(text, other))
            assertSame("and can save it", pane, text.pen)
            assertTrue("nobody sees it any more", texts.leave(text, pane))
            val again = open("a.txt")
            assertSame(text, again)
            assertEquals("first mine", again.content.plain())
            assertTrue(again.isDirty)
        }

    @Test(timeout = 30_000)
    fun `typing and taking it back is no change`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            text.edit(pane)
            text.type("!")
            assertTrue(text.isDirty)
            text.content.undo()
            assertFalse(text.isDirty)
            text.type("!")
            text.revert()
            assertFalse(text.isDirty)
            text.content.undo()
            assertEquals("reverting can be undone", "first!", text.content.plain())
        }

    @Test(timeout = 30_000)
    fun `a file that cannot be written is not opened for typing`() =
        on {
            file("a.txt").writeText("first")
            file("a.txt").setWritable(false)
            val text = open("a.txt")
            if (text.onlyRead == null) return@on // A run as root may write everything.
            text.edit(pane)
            assertNull(text.pen)
        }

    @Test(timeout = 30_000)
    fun `a save is told to the folder it is in`() =
        on {
            file("a.txt").writeText("first")
            val text = open("a.txt")
            val told = CompletableDeferred<Event>()
            app.launch(start = CoroutineStart.UNDISPATCHED) {
                told.complete(events.first { it is Event.FolderChanged })
            }
            text.edit(pane)
            text.type(" mine")
            text.saved()
            assertEquals("", (withTimeout(20.seconds) { told.await() } as Event.FolderChanged).path)
        }

    @Test(timeout = 30_000)
    fun `what is typed in a vault is in memory alone, and comes back when it is unlocked`() =
        on {
            val vaults = VaultsModel(core, places)
            vaults.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            vaults.create(phone, "")
            until("the vault is made") { vaults.state.value.made != null }
            val inside =
                vaults.state.value.made
                    ?.vault
                    ?.locationId ?: error("no folder inside")
            places.reload()
            core.newFile(inside, "", "secret.txt", "first".toByteArray())
            val text = open("secret.txt", inside)
            text.edit(pane)
            text.type(" mine-typed-secret")
            text.keepNow()
            until("it is kept") { inside in texts.drafts.secret.value }
            val vault =
                core
                    .vaults()
                    .single()
                    .vault.id
            assertTrue(core.lockVault(vault))
            until("it is locked") {
                places.state.value.vaults
                    .none { it.unlocked }
            }
            delay(200)
            nowhereIn("typed-secret", temporary.root)
            texts.leave(text, pane)
            vaults.edit { it.copy(password = "correct horse") }
            val opened = CompletableDeferred<Long>()
            vaults.unlock(vault, opened::complete)
            opened.await()
            places.reload()
            val again = open("secret.txt", inside)
            until("it is back") { again.isDirty }
            assertNotSame(text, again)
            assertNull("without a question", again.offer)
            assertEquals("first mine-typed-secret", again.content.plain())
            again.saved()
            assertEquals(Saving.Idle, again.saving)
            assertArrayEquals("first mine-typed-secret".toByteArray(), core.readSmall(inside, "secret.txt").bytes)
            until("nothing is kept") {
                texts.drafts.secret.value
                    .isEmpty()
            }
            nowhereIn("typed-secret", temporary.root)
            assertTrue(kept.list().orEmpty().isEmpty())
        }

    @Test(timeout = 30_000)
    fun `a screen that closes while the vault locks does not make a question of what was typed`() =
        on {
            file("a.txt").writeText("first")
            // In the place of a vault: what matters is the order of the two.
            val text = open("a.txt")
            text.edit(pane)
            text.type(" mine")
            val locking = app.launch(start = CoroutineStart.UNDISPATCHED) { text.lockOut() }
            text.close(pane)
            locking.join()
            delay(200)
            assertTrue("it comes back by itself", texts.drafts.find(phone, "a.txt")?.returns == true)
        }

    private fun nowhereIn(
        words: String,
        folder: File,
    ) {
        for (encoding in listOf(Charsets.UTF_8, Charsets.UTF_16LE, Charsets.UTF_16BE)) {
            val wanted = String(words.toByteArray(encoding), Charsets.ISO_8859_1)
            val found = folder.walk().filter { it.isFile && wanted in String(it.readBytes(), Charsets.ISO_8859_1) }
            assertEquals("found as $encoding", emptyList<File>(), found.toList())
        }
    }
}
