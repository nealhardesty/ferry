package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.ReviewModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.EventListener
import uniffi.ferry_ffi.EventSubscription
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.RunResult
import uniffi.ferry_ffi.RunTrigger
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest
import java.io.File
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/** A vault that a sync opened is not open for a person (SPEC §10.5). */
class OpenedVaultsTest : CoreFixture() {
    private val told = MutableSharedFlow<Event>(replay = 256, extraBufferCapacity = 4096)
    private var clock = 0L
    private lateinit var opened: OpenedVaults
    private lateinit var guarded: GuardedCore
    private lateinit var ears: EventSubscription

    @Before
    fun guard() {
        opened = OpenedVaults(core, scope, now = { clock }) { told.tryEmit(it) }
        guarded = GuardedCore(core, opened)
        ears =
            core.subscribe(
                object : EventListener {
                    override fun onEvent(event: Event) {
                        if (opened.hear(event)) told.tryEmit(event)
                    }
                },
            )
    }

    private data class Made(
        val vault: Long,
        val inside: Long,
    )

    private suspend fun vault(): Made {
        val folder = guarded.addSyncFolder(places.phone().id, "Kept", createFolder = true).id
        val made =
            guarded.createVault(
                VaultCreateRequest(
                    locationId = folder,
                    name = "Kept",
                    password = PASSWORD,
                    cipher = VaultCipher.AES_GCM,
                    keepPassword = true,
                    unattended = true,
                    lockAfterSecs = null,
                ),
            )
        places.reload()
        return Made(made.vault.id, made.vault.locationId!!)
    }

    /** A sync of Letters into it that ran once while it was open. */
    private suspend fun synced(made: Made): Long {
        File(storage.root, "Letters").mkdirs()
        File(storage.root, "Letters/first.txt").writeText("first")
        val sync = newSync(SyncFolder.Existing(places.phone().id, "Letters"), SyncFolder.Existing(made.inside, ""))
        syncs.run(sync)
        waitForStatus(sync, SyncStatus.UpToDate)
        return sync
    }

    private suspend fun runs(sync: Long) = core.startSync(sync, RunTrigger.SCHEDULED).wait()

    private suspend fun names(made: Made) =
        guarded
            .browse(BrowseRequest(locationId = made.inside, path = "", mode = BrowseMode.REFRESH))
            .items
            .map { it.name }

    private suspend fun isRefused(work: suspend () -> Unit): Boolean =
        try {
            work()
            false
        } catch (error: FerryException.Locked) {
            error.detail.code == "vault.locked"
        }

    private suspend fun locksAgain(made: Made) =
        withTimeout(30.seconds) { while (core.vault(made.vault).unlocked) delay(50) }

    @Test
    fun `whoever makes a vault has it open, and it stays open beside a sync`() =
        runBlocking {
            val made = vault()
            assertTrue(guarded.vaults().single().unlocked)
            val sync = synced(made)
            runs(sync)
            delay(3.seconds)
            assertTrue(core.vault(made.vault).unlocked)
            assertEquals(listOf("first.txt"), names(made))
        }

    @Test
    fun `a vault that a sync opens is shut for whoever looks, and locked after the sync`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            assertTrue(guarded.lockVault(made.vault))
            withTimeout(30.seconds) { told.first { it is Event.VaultLocked } }
            val before = told.replayCache.count { it is Event.VaultUnlocked }

            File(storage.root, "Letters/second.txt").writeText("second")
            runs(sync)
            assertFalse(guarded.vaults().single().unlocked)
            assertTrue(isRefused { names(made) })
            locksAgain(made)
            assertEquals("no screen hears of it", before, told.replayCache.count { it is Event.VaultUnlocked })

            guarded.unlockVault(made.vault, PASSWORD, false)
            assertEquals(listOf("first.txt", "second.txt"), names(made).sorted())
        }

    @Test
    fun `only to look does not open it, whatever is asked`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            guarded.lockVault(made.vault)
            val at = made.inside
            assertTrue(isRefused { names(made) })
            assertTrue(isRefused { guarded.stat(at, "first.txt") })
            assertTrue(isRefused { guarded.openFile(at, "first.txt").wait() })
            assertTrue(isRefused { guarded.search(at, "", "first", false).nextBatch() })
            assertTrue(isRefused { guarded.thumbnail(at, "first.txt", false, null, null, null, 1) })
            assertTrue(isRefused { guarded.measure(at, listOf("first.txt")) })
            assertTrue(isRefused { guarded.playAddress(at, "first.txt") })
            assertTrue(isRefused { guarded.previewSync(sync) })
            assertFalse(core.vault(made.vault).unlocked)
        }

    @Test
    fun `a wrong password opens nothing while a sync has it open, and the right one does`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            guarded.lockVault(made.vault)
            // The core opens it by itself, as it does for a run.
            core.stat(made.inside, "first.txt")
            val wrong = runCatching { guarded.unlockVault(made.vault, "wrong horse", false) }
            assertTrue(wrong.isFailure)
            assertFalse(guarded.vault(made.vault).unlocked)
            assertTrue(isRefused { names(made) })

            guarded.unlockVault(made.vault, PASSWORD, false)
            runs(sync)
            delay(3.seconds)
            assertTrue(guarded.vault(made.vault).unlocked)
            assertEquals(listOf("first.txt"), names(made))
        }

    @Test
    fun `coming back during a run ends nothing, and the vault is shut until the run is over`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            guarded.lockVault(made.vault)
            repeat(MANY) { File(storage.root, "Letters/$it.bin").writeBytes(ByteArray(100_000)) }
            val run = core.startSync(sync, RunTrigger.SCHEDULED)
            withTimeout(30.seconds) { while (!core.vault(made.vault).unlocked) delay(5) }
            opened.returned()
            assertTrue("the run has it", core.runningSyncs().isNotEmpty())
            assertTrue(core.vault(made.vault).unlocked)
            assertFalse(guarded.vault(made.vault).unlocked)
            assertTrue(isRefused { names(made) })

            assertEquals(RunResult.DONE, run.wait().run.result)
            locksAgain(made)
            guarded.unlockVault(made.vault, PASSWORD, false)
            assertEquals(MANY + 1, names(made).size)
        }

    @Test
    fun `with no run it is locked before whoever comes back sees anything`() =
        runBlocking {
            val made = vault()
            guarded.lockVault(made.vault)
            core.stat(made.inside, "")
            withTimeout(30.seconds) {
                while (core.vault(made.vault).unlocked) {
                    opened.returned()
                    delay(10)
                }
            }
        }

    @Test
    fun `syncs do not keep a vault open for a person who has not used it`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            clock += 9.minutes.inWholeMilliseconds
            opened.returned()
            assertEquals(listOf("first.txt"), names(made))
            clock += 9.minutes.inWholeMilliseconds
            runs(sync)
            opened.returned()
            assertTrue("looking at it was use", guarded.vault(made.vault).unlocked)
            clock += 1.minutes.inWholeMilliseconds
            opened.returned()
            assertFalse(guarded.vault(made.vault).unlocked)
            assertTrue(told.replayCache.any { it is Event.VaultLocked })
            locksAgain(made)
        }

    @Test
    fun `after a new start nobody has opened anything`() =
        runBlocking {
            val made = vault()
            assertTrue(core.vault(made.vault).unlocked)
            val next = OpenedVaults(core, scope) {}
            assertFalse(GuardedCore(core, next).vault(made.vault).unlocked)
            assertTrue(isRefused { GuardedCore(core, next).stat(made.inside, "") })
        }

    @Test
    fun `a review asks for the vault, and lists the changes once it is open`() =
        runBlocking {
            val made = vault()
            val sync = synced(made)
            guarded.lockVault(made.vault)
            File(storage.root, "Letters/second.txt").writeText("second")
            val model = ReviewModel(guarded, sync, told)
            withTimeout(30.seconds) { model.state.first { it.needsVault } }
            assertNull(model.state.value.pairs)
            guarded.unlockVault(made.vault, PASSWORD, false)
            withTimeout(30.seconds) { model.state.first { now -> now.items.any { it.path == "second.txt" } } }
            guarded.lockVault(made.vault)
            withTimeout(30.seconds) { model.state.first { it.needsVault && it.pairs == null } }
            Unit
        }

    private companion object {
        const val PASSWORD = "correct horse"
        const val MANY = 150
    }
}
