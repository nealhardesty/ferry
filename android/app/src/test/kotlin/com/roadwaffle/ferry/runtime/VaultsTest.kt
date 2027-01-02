package com.roadwaffle.ferry.runtime

import androidx.lifecycle.viewModelScope
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.browse.FolderModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.ui.vaults.VaultFormState
import com.roadwaffle.ferry.ui.vaults.VaultSigns
import com.roadwaffle.ferry.ui.vaults.VaultsModel
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.ItemKind
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.VaultCipher
import java.io.File
import kotlin.time.Duration.Companion.minutes

/** A vault made here, locked, refused a wrong password, and opened again. */
class VaultsTest : CoreFixture() {
    private suspend fun VaultsModel.done(start: VaultsModel.((Long) -> Unit) -> Unit): Long {
        val opened = CompletableDeferred<Long>()
        start(opened::complete)
        return withTimeout(2.minutes) { opened.await() }
    }

    /** Everything it was asked for is over. */
    private suspend fun VaultsModel.settled() =
        viewModelScope.coroutineContext.job.children
            .forEach { it.join() }

    private suspend fun VaultsModel.made(location: Long): Long {
        create(location, "")
        val made = withTimeout(2.minutes) { state.first { it.made != null || it.problem != null } }
        return made.made?.vault?.locationId ?: error("not made: ${made.problem?.code}")
    }

    private suspend fun list(
        location: Long,
        path: String = "",
    ) = core.browse(BrowseRequest(locationId = location, path = path, mode = BrowseMode.REFRESH)).items

    @Test
    fun `a vault is made in a folder of its own, locks, and opens only with its password`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            assertNull(model.state.value.missing())
            val inside = model.made(phone)
            assertEquals("the password is not kept in the form", "", model.state.value.password)
            places.reload()
            assertTrue("what is pasted into it is added, not uploaded", places.state.value.isHere(inside))
            assertTrue(places.state.value.isHere(phone))
            assertFalse("a place that is gone", places.state.value.isHere(-1))
            core.createFolder(inside, "Taxes")
            assertEquals(listOf("Taxes"), list(inside).map { it.name })

            val files = File(storage.root, "Papers")
            assertTrue(File(files, "vault.cryptomator").exists())
            assertFalse("a name can be read from outside", files.walk().any { it.name.contains("Taxes") })
            assertEquals(VaultSigns.VAULT, VaultSigns.of(list(phone, "Papers")))
            assertFalse(
                "the encrypted files are not a place to browse",
                places.state.value.listed.any {
                    it.path ==
                        files.path
                },
            )

            val vault =
                core
                    .vaults()
                    .single()
                    .vault.id
            places.reload()
            assertTrue(
                places.state.value.vaults
                    .single()
                    .unlocked,
            )
            val folder = FolderModel(core, events, inside, "")
            withTimeout(2.minutes) { folder.state.first { it.items.isNotEmpty() } }
            assertTrue(core.lockVault(vault))
            withTimeout(2.minutes) { places.state.first { !it.vaults.single().unlocked } }
            withTimeout(2.minutes) { folder.state.first { it.items.isEmpty() && it.problem != null } }
            model.edit { it.copy(password = "wrong horse") }
            model.unlock(vault) {}
            val refused = withTimeout(2.minutes) { model.state.first { it.problem != null } }
            assertEquals("vault.password.wrong", refused.problem?.code)
            model.edit { it.copy(password = "correct horse") }
            assertEquals(inside, model.done { unlock(vault, it) })
            withTimeout(2.minutes) { folder.state.first { it.items.isNotEmpty() && it.problem == null } }
            assertEquals(listOf("Taxes"), list(inside).map { it.name })
        }

    @Test
    fun `the form is empty before anything leads on, and what is typed from there stays`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            // Hears every state at once and in its turn, so what it types is typed the moment the vault is there.
            val typed = CompletableDeferred<VaultFormState>()
            val types =
                launch(Dispatchers.Unconfined) {
                    model.state.first { it.made != null }.also(typed::complete)
                    model.edit { it.copy(password = "typed at once") }
                }
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            model.made(phone)
            types.join()
            model.settled()
            assertEquals("typed at once", model.state.value.password)
            assertEquals("", typed.await().password)
            assertFalse(typed.await().working)
            val vault =
                core
                    .vaults()
                    .single()
                    .vault.id

            suspend fun leadsOn(start: VaultsModel.((Long) -> Unit) -> Unit) {
                model.edit { it.copy(password = "correct horse") }
                val seen = CompletableDeferred<VaultFormState>()
                model.start {
                    seen.complete(model.state.value)
                    model.edit { now -> now.copy(name = "typed from there") }
                }
                val then = withTimeout(2.minutes) { seen.await() }
                assertEquals("", then.password)
                assertFalse(then.working)
                model.settled()
                assertEquals("typed from there", model.state.value.name)
            }
            leadsOn { unlock(vault, it) }
            core.removeVault(vault)
            leadsOn { openHere(phone, "Papers", "Papers", it) }
        }

    @Test
    fun `a vault that is only a folder is added when its password opens it, and not before`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            model.made(phone)
            core.removeVault(
                core
                    .vaults()
                    .single()
                    .vault.id,
            )
            assertTrue(core.vaults().isEmpty())

            model.edit { it.copy(password = "wrong horse") }
            model.openHere(phone, "Papers", "Papers") {}
            withTimeout(2.minutes) { model.state.first { it.problem != null } }
            assertTrue(core.vaults().isEmpty())
            model.edit { it.copy(password = "correct horse") }
            model.done { openHere(phone, "Papers", "Papers", it) }
            assertTrue(core.vaults().single().unlocked)
        }

    @Test
    fun `what waited for a vault goes on when it is opened, and no folder in it is written down`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            val inside = model.made(phone)
            places.reload()
            assertTrue(places.state.value.mayRemember(phone))
            assertFalse(places.state.value.mayRemember(inside))
            assertFalse("a place that is not known", places.state.value.mayRemember(9999))

            File(storage.root, "Letters").mkdirs()
            val sync = newSync(SyncFolder.Existing(phone, "Letters"), SyncFolder.Existing(inside, ""))
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            core.updateSync(
                sync,
                core
                    .sync(sync)
                    .sync.settings
                    .copy(triggers = listOf(SyncTrigger.OnOpen)),
            )
            val vault =
                core
                    .vaults()
                    .single()
                    .vault.id
            core.lockVault(vault)
            File(storage.root, "Letters/new.txt").writeText("new")
            syncs.run(sync)
            withTimeout(1.minutes) {
                syncs.state.first { now -> now.sync(sync)?.let(now::status) is SyncStatus.Waiting }
            }

            model.edit { it.copy(password = "correct horse") }
            model.done { unlock(vault, it) }
            waitForStatus(sync, SyncStatus.UpToDate)
            assertEquals(listOf("new.txt"), list(inside).filter { it.kind == ItemKind.FILE }.map { it.name })
        }

    @Test
    fun `a folder is looked at before anything is asked, and nothing is left behind`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            File(storage.root, "Plain").mkdirs()
            model.look(phone, "Plain")
            val none = withTimeout(1.minutes) { model.state.first { it.found != null } }
            assertEquals(false, none.found)
            assertEquals(R.string.vault_none, none.problem?.headline)
            places.reload()
            assertEquals(
                "no place to browse is made",
                listOf(phone),
                places.state.value.listed
                    .map { it.id },
            )

            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            model.made(phone)
            core.removeVault(
                core
                    .vaults()
                    .single()
                    .vault.id,
            )
            model.look(phone, "Papers")
            val found = withTimeout(1.minutes) { model.state.first { it.found != null } }
            assertEquals(true, found.found)
            assertEquals("Papers", found.name)
        }

    @Test
    fun `a vault can be made in the chosen folder itself, with its own cipher and time`() =
        runBlocking {
            val phone = places.phone().id
            File(storage.root, "Mine").mkdirs()
            val model = VaultsModel(core, places)
            model.edit {
                it.copy(
                    name = "Papers",
                    password = "correct horse",
                    again = "correct horse",
                    cipher = VaultCipher.AES_CTR_HMAC,
                    lockAfterSecs = 60u,
                    inFolderItself = true,
                )
            }
            model.create(phone, "Mine")
            val made = withTimeout(2.minutes) { model.state.first { it.made != null || it.problem != null } }.made
            assertTrue(File(storage.root, "Mine/vault.cryptomator").exists())
            assertEquals(VaultCipher.AES_CTR_HMAC, made?.cipher)
            assertEquals(60u, made?.lockAfterSecs)
        }

    @Test
    fun `unlock and sync starts one run, and not a second by itself`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            val inside = model.made(phone)
            places.reload()
            assertTrue("a vault on this phone needs no network", places.state.value.areOffLocalNetwork(listOf(inside)))
            File(storage.root, "Letters").mkdirs()
            val sync = newSync(SyncFolder.Existing(phone, "Letters"), SyncFolder.Existing(inside, ""))
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            val vault =
                core
                    .vaults()
                    .single()
                    .vault.id
            core.lockVault(vault)
            withTimeout(1.minutes) { places.state.first { now -> now.vaults.none { it.unlocked } } }
            val start = SyncStart.of(syncs.state.value.sync(sync)!!, syncs.state.value, places.state.value)
            assertEquals(vault, (start as SyncStart.Unlock).vault.vault.id)

            val before = core.syncRuns(sync, null, 50u).runs.size
            val opener = VaultsModel(core, places, syncs, sync)
            opener.edit { it.copy(password = "correct horse") }
            opener.done { unlock(vault, it) }
            syncs.run(sync)
            waitForStatus(sync, SyncStatus.UpToDate)
            kotlinx.coroutines.delay(1_500)
            assertEquals(before + 1, core.syncRuns(sync, null, 50u).runs.size)
        }

    @Test
    fun `the form says what is still missing, in the order it is filled in`() {
        var form = VaultFormState()
        assertEquals(R.string.vault_missing_name, form.missing())
        form = form.copy(name = "Papers", password = "short")
        assertEquals(R.string.vault_short_password, form.missing())
        form = form.copy(password = "long enough", again = "long enouhg")
        assertEquals(R.string.vault_different, form.missing())
        assertFalse(form.toString().contains("long"))
    }
}
