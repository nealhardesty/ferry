package com.roadwaffle.ferry.ui.syncs

import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.words.Consequence
import com.roadwaffle.ferry.words.choices
import com.roadwaffle.ferry.words.consequence
import com.roadwaffle.ferry.words.deletesForGood
import com.roadwaffle.ferry.words.isComparableText
import com.roadwaffle.ferry.words.newer
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.CompareStatus
import uniffi.ferry_ffi.ConflictChoice
import uniffi.ferry_ffi.ConflictChoice.KEEP_BOTH
import uniffi.ferry_ffi.ConflictChoice.KEEP_HUB
import uniffi.ferry_ffi.ConflictChoice.KEEP_TARGET
import uniffi.ferry_ffi.ConflictKind
import uniffi.ferry_ffi.ConflictRecord
import uniffi.ferry_ffi.ConflictVersion
import uniffi.ferry_ffi.DiffLine
import uniffi.ferry_ffi.DiffLineKind
import uniffi.ferry_ffi.SyncMode
import uniffi.ferry_ffi.SyncSide
import uniffi.ferry_ffi.TrashRecord
import uniffi.ferry_ffi.newSyncDraft
import java.io.File
import java.time.LocalDate
import java.time.ZoneOffset
import kotlin.time.Duration.Companion.seconds

class ConflictTest : CoreFixture() {
    private val sync = newSyncDraft("Notes", 1, listOf(2), SyncMode.TWO_WAY)
    private val kept = sync.copy(useTrash = true)
    private val gone = sync.copy(useTrash = false)

    private fun conflict(
        hub: ConflictVersion = ConflictVersion(5u, 10_000),
        target: ConflictVersion = ConflictVersion(6u, 20_000),
        path: String = "notes.txt",
        isFolder: Boolean = false,
    ) = ConflictRecord(
        1,
        1,
        1,
        1,
        2,
        path,
        ConflictKind.BOTH_CHANGED,
        isFolder,
        hub,
        target,
        null,
        true,
        null,
        null,
        0,
        null,
    )

    @Test
    fun `a version that no trash will hold is asked about, and keeping both never is`() {
        val conflict = conflict()
        listOf(KEEP_HUB, KEEP_TARGET).forEach {
            assertFalse(conflict.deletesForGood(it, kept))
            assertTrue(conflict.deletesForGood(it, gone))
            assertTrue("not known", conflict.deletesForGood(it, null))
        }
        assertFalse(conflict.deletesForGood(KEEP_BOTH, gone))
        val mirror = gone.copy(mode = SyncMode.MIRROR)
        assertTrue(conflict.deletesForGood(KEEP_HUB, mirror))
        assertFalse("the first folder is never changed", conflict.deletesForGood(KEEP_TARGET, mirror))
    }

    @Test
    fun `only what can be done is offered, and what it does is said`() {
        val none = ConflictVersion(null, null)
        assertEquals(ConflictChoice.entries, conflict().choices())
        assertEquals(listOf(KEEP_BOTH), conflict(hub = none, isFolder = true).choices())
        assertEquals(listOf(KEEP_TARGET, KEEP_BOTH), conflict(hub = none).choices())
        assertEquals(Consequence.ONLY_BOTH, conflict(isFolder = true).consequence(kept))
        assertEquals(Consequence.TRASH, conflict().consequence(kept))
        assertEquals(Consequence.NO_TRASH, conflict().consequence(gone))
        assertEquals(Consequence.NO_TRASH, conflict().consequence(null))
        assertEquals(Consequence.ONE_WAY, conflict().consequence(kept.copy(mode = SyncMode.MIRROR)))
        assertEquals(Consequence.ONE_WAY_NO_TRASH, conflict().consequence(gone.copy(mode = SyncMode.MIRROR)))
    }

    @Test
    fun `the newer one is told only where the times are really apart`() {
        assertEquals(SyncSide.TARGET, conflict().newer())
        assertEquals(SyncSide.HUB, conflict(hub = ConflictVersion(5u, 30_000)).newer())
        assertNull(conflict(hub = ConflictVersion(5u, 18_000)).newer())
        assertNull(conflict(hub = ConflictVersion(5u, null)).newer())
    }

    @Test
    fun `texts are compared, and nothing else is`() {
        assertTrue(conflict().isComparableText())
        assertTrue("one is empty", conflict(hub = ConflictVersion(0u, 1)).isComparableText())
        assertFalse(conflict(ConflictVersion(0u, 1), ConflictVersion(0u, 1)).isComparableText())
        assertFalse(conflict(path = "photo.jpg").isComparableText())
        assertFalse(conflict(hub = ConflictVersion(null, null)).isComparableText())
    }

    private fun lines(shape: String) =
        shape.mapIndexed { at, sign ->
            val number = at.toUInt() + 1u
            when (sign) {
                '-' -> DiffLine(DiffLineKind.REMOVED, number, null, "$at")
                '+' -> DiffLine(DiffLineKind.ADDED, null, number, "$at")
                else -> DiffLine(DiffLineKind.UNCHANGED, number, number, "$at")
            }
        }

    @Test
    fun `long runs of same lines are folded but for three beside a change`() {
        val file = lines("=".repeat(10) + "-+" + "=".repeat(10) + "+" + "=".repeat(4))
        val rows = compareRows(file, emptySet(), twoColumns = false)
        assertEquals(
            listOf(CompareRow.Fold(0, 7), CompareRow.Fold(12, 4)),
            rows.filterIsInstance<CompareRow.Fold>(),
        )
        assertEquals("one line is not worth a fold", 27 - 11 + 2, rows.size)
        val opened = compareRows(file, setOf(0, 12), twoColumns = false)
        assertEquals(27, opened.size)
    }

    @Test
    fun `in two columns the lines that took each other's place stand side by side`() {
        val rows = compareRows(lines("=--+="), emptySet(), twoColumns = true).map { it as CompareRow.Lines }
        assertEquals(
            listOf("0" to "0", "1" to "3", "2" to null, "4" to "4"),
            rows.map {
                it.first?.text to
                    it.other?.text
            },
        )
    }

    @Test
    fun `how a text begins leaves out a letter cut in two`() {
        assertEquals("ä", beginning("äö".toByteArray().copyOf(3)))
        assertNull(beginning(byteArrayOf(0, 1, 2, 0)))
        assertEquals(8, beginning("line\n".repeat(50).toByteArray())?.lines()?.size)
    }

    private suspend fun run(id: Long) {
        val before = core.sync(id).sync.let { core.sync(id).lastRun?.id }
        syncs.run(id)
        withTimeout(30.seconds) {
            syncs.state.first { state ->
                val now = state.sync(id)
                now != null && !now.running && now.lastRun?.id != before && now.lastRun?.endedMs != null
            }
        }
    }

    /** A sync of two folders of the phone, and one file emptied in the first after both had it. */
    private suspend fun emptied(): Long {
        val first = File(storage.root, "One").apply { mkdirs() }
        File(storage.root, "Two").mkdirs()
        File(first, "a.txt").writeText("one\ntwo\n")
        val phone = places.phone().id
        val id = newSync(SyncFolder.Existing(phone, "One"), SyncFolder.Existing(phone, "Two"))
        run(id)
        File(first, "a.txt").writeText("")
        run(id)
        return id
    }

    @Test
    fun `what is chosen is what the files become, and it is listed as resolved`() =
        runBlocking {
            val id = emptied()
            val open = Conflicts.read(core, null).open.single()
            assertEquals(ConflictKind.EMPTY_REPLACEMENT, open.kind)
            val compared = Compared.Done(core.compareConflict(open.id, WHOLE_FILE))
            assertEquals(CompareStatus.DIFFERENT, compared.status)
            assertEquals(0 to 2, compared.onlyFirst to compared.onlyOther)
            assertEquals("a.txt", core.fileAt(open.location(SyncSide.HUB), "a.txt")?.name)
            assertNull(core.fileAt(open.location(SyncSide.HUB), "b.txt"))

            assertTrue(core.resolveConflict(open.id, KEEP_TARGET))
            assertEquals("one\ntwo\n", File(storage.root, "One/a.txt").readText())
            val after = Conflicts.read(core, id)
            assertTrue(after.open.isEmpty())
            assertEquals(open.id, after.resolved.single().id)

            // The empty file went to the trash of the first folder, and something is where it was.
            val day = SyncTrash.read(core, id).days.single()
            assertEquals(PutBack(0, 1), SyncTrash.putBack(core, day))
            File(storage.root, "One/a.txt").delete()
            assertEquals(PutBack(1, 0), SyncTrash.putBack(core, day))
            assertEquals("", File(storage.root, "One/a.txt").readText())
        }

    @Test
    fun `keeping both leaves both`() =
        runBlocking {
            emptied()
            assertTrue(
                core.resolveConflict(
                    Conflicts
                        .read(core, null)
                        .open
                        .single()
                        .id,
                    KEEP_BOTH,
                ),
            )
            val texts = File(storage.root, "Two").listFiles { file -> file.isFile }.orEmpty().map { it.readText() }
            assertTrue("one\ntwo\n" in texts)
            assertEquals("", File(storage.root, "One/a.txt").readText())
        }

    @Test
    fun `the trash is listed by place and day, the newest first`() {
        fun item(
            place: Long,
            id: Long,
            at: String,
        ) = TrashItem(
            place,
            TrashRecord(
                id,
                1,
                SyncSide.HUB,
                "$id",
                "t",
                false,
                10u,
                java.time.Instant
                    .parse(at)
                    .toEpochMilli(),
                0,
            ),
        )
        val days =
            SyncTrash.byDay(
                listOf(
                    item(1, 1, "2027-01-01T10:00:00Z"),
                    item(2, 2, "2027-01-01T11:00:00Z"),
                    item(1, 3, "2027-01-02T01:00:00Z"),
                    item(1, 4, "2027-01-01T12:00:00Z"),
                ),
                ZoneOffset.UTC,
            )
        assertEquals(listOf(listOf(3L), listOf(4L, 1L), listOf(2L)), days.map { day -> day.items.map { it.entry.id } })
        assertEquals(LocalDate.of(2027, 1, 2), days.first().day)
        assertEquals(20uL, days[1].bytes)
    }

    @Test
    fun `the problems of every sync are read, each with the folder it is in`() =
        runBlocking {
            val inner = File(storage.root, "One/In").apply { mkdirs() }
            File(storage.root, "Two").mkdirs()
            File(inner, ".syncignore").writeBytes(byteArrayOf(0))
            val phone = places.phone().id
            val id = newSync(SyncFolder.Existing(phone, "One"), SyncFolder.Existing(phone, "Two"))
            run(id)
            val found = SyncProblems.read(core, null).single()
            val issue = found.issues.single()
            assertEquals("In/.syncignore" to "ignore_unreadable", issue.path to issue.code)
            assertEquals(found.sync.sync.settings.hubLocationId, found.location(issue))
        }
}
