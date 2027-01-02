package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.browse.FolderModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.ui.vaults.VaultFormState
import com.roadwaffle.ferry.ui.vaults.VaultSigns
import com.roadwaffle.ferry.ui.vaults.VaultsModel
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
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
import java.io.File
import kotlin.time.Duration.Companion.minutes

/** A vault made here, locked, refused a wrong password, and opened again. */
class VaultsTest : CoreFixture() {
    private suspend fun VaultsModel.done(start: VaultsModel.((Long) -> Unit) -> Unit): Long {
        val opened = CompletableDeferred<Long>()
        start(opened::complete)
        return withTimeout(2.minutes) { opened.await() }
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
            val inside = model.done { create(phone, "", it) }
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
    fun `a vault that is only a folder is added when its password opens it, and not before`() =
        runBlocking {
            val phone = places.phone().id
            val model = VaultsModel(core, places)
            model.edit { it.copy(name = "Papers", password = "correct horse", again = "correct horse") }
            model.done { create(phone, "", it) }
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
            val inside = model.done { create(phone, "", it) }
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
