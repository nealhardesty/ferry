package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.DeviceEnvironment
import uniffi.ferry_ffi.DueRequest
import uniffi.ferry_ffi.NetworkKind
import uniffi.ferry_ffi.SyncTrigger
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest
import uniffi.ferry_ffi.WakeKind
import java.io.File

/** What another app may ask (SPEC §21.2): only with leave and the key, and never past a guard. */
class AutomationTest : CoreFixture() {
    private val begun = mutableListOf<Long?>()
    private var busy = false
    private val nobody = ReplyTo(null, null)

    private val shown = mutableListOf<Destination>()
    private val saved = mutableListOf<Pair<List<File>, String>>()

    private val secrets = MemorySecrets()

    private fun automation() =
        Automation(
            core,
            syncs,
            secrets,
            begin = { sync, _ ->
                if (!busy) begun += sync
                !busy
            },
            places = places,
            show = {
                shown += it
                Answer(Answer.TOLD)
            },
            save = { files, to -> saved += files to to.path },
            roots = { listOf(storage.root) },
        )

    private suspend fun synced(files: Int): Long {
        val photos = File(storage.root, "Photos").apply { mkdirs() }
        repeat(files) { File(photos, "$it.txt").writeText("$it") }
        val id = newSync(SyncFolder.Existing(places.phone().id, "Photos"), SyncFolder.New(hidden = false))
        syncs.run(id)
        waitForStatus(id, SyncStatus.UpToDate)
        return id
    }

    private suspend fun asked(sync: Long?): Answer {
        core.reportEnvironment(DeviceEnvironment(NetworkKind.WIFI, null, true, false, emptyList(), 1uL shl 40))
        val report = core.runDueUntil(DueRequest(WakeKind.AUTOMATION, null, sync, inBackground = true)).wait()
        return if (sync == null) Answer.ofDue(report) else Answer.ofSync(report)
    }

    @Test
    fun `who let apps start syncs has not let them use Ferry, and the key of then is gone`() =
        runBlocking<Unit> {
            core.setSettingBool(Automation.NARROWER, true)
            secrets.set(Automation.NARROWER_KEY, "a key an app has")
            val one = automation()
            one.forgetNarrower()
            assertFalse(one.isAllowed())
            assertFalse(core.settingBool(Automation.NARROWER))
            assertFalse(Automation.NARROWER_KEY in secrets.names)
            assertNull(one.take(Ask.EverythingDue, "a key an app has", nobody))

            one.allow(true)
            assertNull(one.take(Ask.EverythingDue, "a key an app has", nobody))
            assertTrue(begun.isEmpty())
            val key = one.key()
            one.take(Ask.EverythingDue, key, nobody)
            assertEquals(1, begun.size)
            // At the next start nothing of the new one is touched.
            one.forgetNarrower()
            assertTrue(one.isAllowed())
            assertEquals(key, one.key())
        }

    @Test
    fun `nothing is heeded without leave, nor without the key`() =
        runBlocking<Unit> {
            val one = automation()
            assertFalse(one.isAllowed())
            assertNull(one.take(Ask.EverythingDue, one.key(), nobody))
            assertNull(one.last.value)

            one.allow(true)
            val key = one.key()
            for (wrong in listOf(null, "", key.dropLast(1), key.uppercase() + "0")) {
                assertNull(one.take(Ask.EverythingDue, wrong, nobody))
                assertFalse(one.last.value!!.taken)
            }
            assertTrue(begun.isEmpty())
            assertNull(one.take(Ask.EverythingDue, key, nobody))
            assertEquals(listOf<Long?>(null), begun)
            assertTrue(one.last.value!!.taken)

            assertNotEquals(key, one.newKey())
            one.take(Ask.EverythingDue, key, nobody)
            assertFalse(one.last.value!!.taken)
            one.allow(false)
            one.take(Ask.EverythingDue, one.key(), nobody)
            assertEquals(1, begun.size)
        }

    @Test
    fun `a sync is asked for by its number, and what cannot run says why`() =
        runBlocking<Unit> {
            val id = synced(1)
            val one = automation()
            one.allow(true)
            val key = one.key()
            assertNull(one.take(Ask.Sync(id), key, nobody))
            assertEquals(listOf<Long?>(id), begun)
            busy = true
            assertEquals(Answer(Answer.WAITING, "running"), one.take(Ask.Sync(id), key, nobody))
            busy = false
            assertEquals(Answer(Answer.FAILED, "sync.unknown"), one.take(Ask.Sync(id + 99), key, nobody))
            assertEquals(Answer(Answer.FAILED, "request.unknown"), one.take(null, key, nobody))
            core.setSyncEnabled(id, false)
            assertEquals(Answer(Answer.FAILED, "sync.sync_disabled"), one.take(Ask.Sync(id), key, nobody))
            assertEquals(1, begun.size)
        }

    @Test
    fun `how a sync stands is told in codes`() =
        runBlocking<Unit> {
            val id = synced(1)
            syncs.state.first { it.loaded && it.syncs.isNotEmpty() }
            val one = automation()
            one.allow(true)
            val answer = one.take(Ask.Status(id), one.key(), nobody)!!
            assertEquals("up_to_date", answer.outcome)
            assertTrue(answer.lastRun!! > 0)
            val all = one.take(Ask.Status(null), one.key(), nobody)!!
            assertEquals(mapOf("up_to_date" to 1, "syncs" to 1), all.numbers)
        }

    @Test
    fun `a run that was asked for copies, and says how much`() =
        runBlocking<Unit> {
            val id = synced(1)
            assertEquals(Answer.NOTHING, asked(id).outcome)
            File(storage.root, "Photos/new.txt").writeText("new")
            val answer = asked(id)
            assertEquals(Answer.RAN, answer.outcome)
            assertEquals(1, answer.numbers["files"])
            assertEquals("new", File(storage.root, "Ferry/Photos/new.txt").readText())
        }

    @Test
    fun `a guard is not passed because an app asked`() =
        runBlocking<Unit> {
            val id = synced(40)
            repeat(39) { File(storage.root, "Photos/$it.txt").delete() }
            assertEquals(Answer.NEEDS_APPROVAL, asked(id).outcome)
            assertEquals(Answer.NEEDS_APPROVAL, asked(id).outcome)
            assertEquals(40, File(storage.root, "Ferry/Photos").listFiles()!!.count { it.extension == "txt" })
        }

    @Test
    fun `everything due takes those set to run when an app asks, and no other`() =
        runBlocking<Unit> {
            val id = synced(1)
            File(storage.root, "Photos/new.txt").writeText("new")
            assertEquals(Answer.NOTHING, asked(null).outcome)
            val settings = core.sync(id).sync.settings
            core.updateSync(id, settings.copy(triggers = settings.triggers + SyncTrigger.Automation))
            val answer = asked(null)
            assertEquals(Answer.RAN, answer.outcome)
            assertEquals(1, answer.numbers["ran"])
            assertTrue(File(storage.root, "Ferry/Photos/new.txt").exists())
        }

    private suspend fun favorite(
        location: Long,
        path: String,
    ): Long {
        core.addFavourite(location, path)
        return places.state
            .first { state -> state.favourites.any { it.locationId == location && it.path == path } }
            .favourites
            .first { it.locationId == location && it.path == path }
            .id
    }

    @Test
    fun `files go to a favorite folder, and only such as every file manager shows`() =
        runBlocking<Unit> {
            File(storage.root, "Sent").mkdirs()
            val list = File(storage.root, "list.txt").apply { writeText("a") }
            val to = favorite(places.phone().id, "Sent")
            val one = automation()
            val save = { paths: List<String> -> Ask.Save(to, paths) }
            assertNull(one.take(save(listOf(list.path)), one.key(), nobody))
            one.allow(true)
            val key = one.key()

            suspend fun refused(
                why: String,
                ask: Ask,
            ) = assertEquals(Answer(Answer.FAILED, why), one.take(ask, key, nobody))
            val secret = File(temporary.newFolder("own"), "secret").apply { writeText("s") }
            val link = File(storage.root, "link")
            java.nio.file.Files
                .createSymbolicLink(link.toPath(), secret.toPath())
            val climbing = "${storage.root.path}/Sent/../../own/secret"
            for (wrong in listOf(
                secret.path,
                link.path,
                climbing,
                "list.txt",
                "${storage.root.path}/Sent",
                "/nothing",
            )) {
                refused("files.not_found", save(listOf(list.path, wrong)))
            }
            refused("files.none", save(emptyList()))
            refused("files.too_many", save(List(MOST_FILES + 1) { "$it" }))
            refused("favorite.unknown", Ask.Save(to + 9, listOf(list.path)))
            assertTrue(saved.isEmpty())
            assertEquals(
                Answer(Answer.TAKEN, null, mapOf("files" to 1)),
                one.take(save(listOf(list.path)), key, nobody),
            )
            assertEquals(listOf(listOf(list) to "Sent"), saved)
            assertEquals("a", list.readText())
        }

    @Test
    fun `a vault is locked by its number, and never unlocked`() =
        runBlocking<Unit> {
            File(storage.root, "Safe").mkdirs()
            val made =
                core.createVault(
                    VaultCreateRequest(
                        places.phone().id,
                        "Safe",
                        "a made-up one",
                        VaultCipher.AES_GCM,
                        false,
                        false,
                        null,
                    ),
                )
            val inside = made.vault.locationId
            // The core keeps no favorite inside a vault, and if one were there, no app could use it.
            assertTrue(runCatching { core.addFavourite(checkNotNull(inside), "Letters") }.isFailure)
            val one = automation()
            one.allow(true)
            val key = one.key()
            val id = made.vault.id
            assertEquals(Answer(Answer.NOTHING), one.take(Ask.UnlockVault(id), key, nobody))
            assertEquals(Answer(Answer.RAN, null, mapOf("vaults" to 1)), one.take(Ask.LockVault(id), key, nobody))
            assertEquals(Answer(Answer.NOTHING), one.take(Ask.LockVault(id), key, nobody))
            assertEquals(Answer(Answer.TOLD), one.take(Ask.UnlockVault(id), key, nobody))
            assertEquals(listOf<Destination>(Destination.Vault(id, byApp = true)), shown)
            assertFalse(core.vaults().single().unlocked)
            assertEquals(Answer(Answer.FAILED, "vault.unknown"), one.take(Ask.LockVault(id + 5), key, nobody))
            // What is in a vault is no business of another app, not even as a number.
            places.reload()
            assertTrue(
                places.state.value.askable
                    .isEmpty(),
            )
        }

    @Test
    fun `only what is written down can be asked`() {
        assertEquals(Ask.LockVault(2), Ask.of(Ask.LOCK_VAULT, null, vault = 2))
        assertNull(Ask.of(Ask.UNLOCK_VAULT, 2))
        assertNull(Ask.of(Ask.SAVE, null, paths = listOf("/a")))
        assertEquals(Ask.Sync(3), Ask.of(Ask.SYNC, 3))
        assertNull(Ask.of(Ask.SYNC, null))
        assertEquals(Ask.Status(null), Ask.of(Ask.STATUS, null))
        assertNull(Ask.of("com.roadwaffle.ferry.action.DELETE", 3))
        assertNull(Ask.of(null, null))
    }
}
