package com.roadwaffle.ferry.ui.diagnostics

import com.roadwaffle.ferry.runtime.Allowance
import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.runtime.ProcessExit
import com.roadwaffle.ferry.runtime.SelfTest
import com.roadwaffle.ferry.runtime.WakeEntry
import com.roadwaffle.ferry.runtime.WakeSource
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.ui.vaults.VaultsModel
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import java.io.File
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/** Everything a person could mind being read is given a name that is found nowhere else, and then looked for. */
class DiagnosticReportTest : CoreFixture() {
    private val private =
        listOf(
            "Quillfeather", // a connection
            "zanzibar.example", // its server, at home and away
            "orkney.example",
            "marmaduke", // who signs in
            "gooseberry-pie-77", // the password
            "Petrichor", // the share
            "Widdershins", // the sync
            "Flibbertigibbet", // a folder
            "kerfuffle", // a file
            "Collywobbles", // a vault
            "bumbershoot-rain", // its password
            "cattywampus", // what is inside of a file
            "Snickersnee", // the phone's own name
        )

    private fun phone(wakes: List<WakeEntry> = emptyList()) =
        PhoneFacts(
            "Example One",
            "Android 16 (API 36)",
            "en-GB",
            50_000,
            "wifi",
            filesAllowed = true,
            noticesAllowed = false,
            Allowance(asleep = false, restricted = true, bucket = 40, batterySaver = true, dataSaver = false),
            listOf(ProcessExit(1_000, 3)),
            wakes,
            isDebug = true,
        )

    private suspend fun fill() {
        core.setSettingText("general.device_name", "Snickersnee")
        core.setSettingText("diagnostics.log_detail", "normal")
        val smb =
            SmbSettings("zanzibar.example", "orkney.example", 445u, "Petrichor", "marmaduke", "HOME", SmbSignIn.ACCOUNT)
        core.addConnection(ConnectionDraft("Quillfeather", ConnectionSettings.Smb(smb), "gooseberry-pie-77", null))
        val phone = places.phone().id
        val vaults = VaultsModel(core, places)
        vaults.edit { it.copy(name = "Collywobbles", password = "bumbershoot-rain", again = "bumbershoot-rain") }
        val made = CompletableDeferred<Long>()
        vaults.create(phone, "", made::complete)
        withTimeout(2.minutes) { made.await() }
        val folder = File(storage.root, "Flibbertigibbet").apply { mkdirs() }
        File(folder, "kerfuffle.txt").writeText("cattywampus")
        val id = newSync(SyncFolder.Existing(phone, "Flibbertigibbet"), SyncFolder.New(hidden = false))
        syncs.run(id)
        waitForStatus(id, SyncStatus.UpToDate)
        core.updateSync(
            id,
            core
                .syncs()
                .single()
                .sync.settings
                .copy(name = "Widdershins"),
        )
    }

    private fun assertPrivate(
        what: String,
        text: String,
    ) = private.forEach { assertFalse("$what has “$it”", text.contains(it, ignoreCase = true)) }

    @Test
    fun `the report says how Ferry is, and nothing that is anybody's`() =
        runBlocking {
            fill()
            val wake =
                WakeEntry(
                    1,
                    WakeSource.REGULAR,
                    System.currentTimeMillis(),
                    ran = listOf(WakeEntry.Ran(1, "Widdershins", "failed", errorCode = "io: /sdcard/Flibbertigibbet")),
                    waiting = listOf(WakeEntry.Waiting(1, "Widdershins", "wifi")),
                    stop = 10,
                )
            val text = DiagnosticReport.write(core, phone(listOf(wake)), emptyList())
            assertPrivate("the report", text)
            assertFalse("a path", text.contains(temporary.root.path))
            for (line in listOf(
                "integrity: sound",
                "smb",
                "Syncs (1)",
                "last run: done",
                "Vaults (1)",
                "Connections (1)",
                "standby bucket: 40",
                "background use: not allowed",
                "low memory",
                "failed: io 1",
                "waited: wifi 1",
                "not run in this session",
                DiagnosticReport.PROMISE,
            )) {
                assertTrue("“$line” is missing from\n$text", text.contains(line))
            }
            assertFalse("something could not be read:\n$text", text.contains("Could not be read"))
        }

    @Test
    fun `nor does the log, as it is read and shared`() =
        runBlocking {
            fill()
            val out = File(temporary.root, "log.txt")
            core.exportLog(out.path)
            val text = out.readText()
            assertTrue("the log is empty", text.lines().size > 3)
            assertPrivate("the log", text)
            assertFalse("a path", text.contains(storage.root.path))
            val page = out.bufferedReader().use { LogPage.read(it, onlyProblems = false, search = "") }
            // After the heading, which ends at the first empty line.
            val lines = text.substringAfter("\n\n").lines().count { it.isNotBlank() }
            assertEquals("a line of the log is not understood", lines, page.found)
        }

    @Test
    fun `a code is written and what stands behind it is not`() {
        assertEquals("vault.locked", DiagnosticReport.code("vault.locked"))
        assertEquals("fs.denied", DiagnosticReport.code("fs.denied: /storage/emulated/0/Taxes"))
        assertEquals("other", DiagnosticReport.code("No such host nas.example"))
        assertEquals("other", DiagnosticReport.code(""))
    }

    @Test
    fun `the self-test goes through what is there on Android and is in the report`() =
        runBlocking {
            val test = SelfTest(core, events, scope)
            test.begin()
            val done = withTimeout(30.seconds) { test.state.first { !it.running } }
            assertEquals(null, done.problem)
            assertTrue(done.steps.keys.containsAll(com.roadwaffle.ferry.runtime.SelfTestState.SHOWN))
            assertTrue(DiagnosticReport.write(core, phone(), done.steps.values).contains("secrets: passed"))
        }
}
