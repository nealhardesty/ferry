package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.runtime.RemovalPlan.Kind
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.LocationRecord
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest
import java.io.File

/** What leaves Ferry with what was asked for, against the core that refuses anything out of order. */
class RemovalPlanTest : CoreFixture() {
    private suspend fun folder(name: String): LocationRecord =
        core.addLocation(
            LocationDraft(
                name,
                null,
                temporary.newFolder(name).canonicalPath,
                null,
                createFolder = false,
                probe = true,
            ),
        )

    private suspend fun vault(
        on: Long,
        name: String,
    ) = core
        .createVault(VaultCreateRequest(on, name, "a made-up one", VaultCipher.AES_GCM, false, false, null))
        .vault

    private suspend fun RemovalPlan.run() = carryOut(core) { core.removeConnection(it.id) }

    @Test
    fun `a location takes along its syncs and vaults, and no file`() =
        runBlocking {
            val shelf = folder("Shelf")
            val other = folder("Other")
            File(shelf.path, "Photos").mkdir()
            File(other.path, "Copy").mkdir()
            File(shelf.path, "Photos/a.jpg").writeText("a")
            val sync = newSync(SyncFolder.Existing(shelf.id, "Photos"), SyncFolder.Existing(other.id, "Copy"))
            val outer = vault(core.addSyncFolder(shelf.id, "Safe", createFolder = true).id, "Safe")
            core.unlockVault(outer.id, "a made-up one", skipUnreadable = false)
            val inner =
                vault(core.addSyncFolder(checkNotNull(outer.locationId), "Deep", createFolder = true).id, "Deep")
            val plan = checkNotNull(RemovalPlan.make(core, Removing.Location(shelf.id)))
            assertEquals(
                listOf(
                    Kind.SYNC to sync,
                    Kind.VAULT to inner.id,
                    Kind.VAULT to outer.id,
                    Kind.LOCATION to shelf.id,
                ),
                plan.steps.map { it.kind to it.id },
            )
            assertTrue(plan.otherLocations.isEmpty())
            plan.run()
            assertEquals(
                listOf(other.id),
                core.locations().filter { !it.hidden && it.name != storage.name }.map { it.id },
            )
            assertTrue(core.syncs().isEmpty() && core.vaults().isEmpty())
            assertEquals("a", File(shelf.path, "Photos/a.jpg").readText())
            assertTrue(File(shelf.path, "Safe/vault.cryptomator").exists())
            assertNull(RemovalPlan.make(core, Removing.Location(shelf.id)))
        }

    @Test
    fun `a vault leaves with the syncs inside it, and its storage stays a location`() =
        runBlocking {
            val shelf = folder("Shelf")
            val kept = vault(shelf.id, "Safe")
            val plan = checkNotNull(RemovalPlan.make(core, Removing.Vault(kept.id)))
            assertEquals(listOf(Kind.VAULT to kept.id), plan.steps.map { it.kind to it.id })
            plan.run()
            assertTrue(core.vaults().isEmpty())
            assertTrue(core.locations().any { it.id == shelf.id })
        }

    @Test
    fun `a connection takes its locations along`() =
        runBlocking {
            val smb = SmbSettings("nas.example", null, 445u, "", "ann", null, SmbSignIn.ACCOUNT)
            val connection = core.addConnection(ConnectionDraft("NAS", ConnectionSettings.Smb(smb), "made-up", null))
            val on =
                listOf("Media", "Work").map {
                    core.addLocation(LocationDraft(it, connection.id, it, null, createFolder = false, probe = false)).id
                }
            val plan = checkNotNull(RemovalPlan.make(core, Removing.Connection(connection.id)))
            assertEquals(on.toSet(), plan.otherLocations.map { it.id }.toSet())
            assertEquals(Kind.CONNECTION, plan.steps.last().kind)
            plan.run()
            assertTrue(core.connections().isEmpty())
            assertTrue(coreSecrets.names.isEmpty())
        }

    @Test
    fun `a removal that stops says what went and what did not, and can go on`() =
        runBlocking {
            val smb = SmbSettings("nas.example", null, 445u, "", "ann", null, SmbSignIn.GUEST)
            val connection = core.addConnection(ConnectionDraft("NAS", ConnectionSettings.Smb(smb), null, null))
            core.addLocation(LocationDraft("Media", connection.id, "Media", null, createFolder = false, probe = false))
            val plan = checkNotNull(RemovalPlan.make(core, Removing.Connection(connection.id)))
            try {
                plan.carryOut(core) { error("made up") }
                fail("it should have stopped")
            } catch (stopped: RemovalPlan.Stopped) {
                assertEquals(listOf("Media"), stopped.removed.map { it.name })
                assertEquals(listOf("NAS"), stopped.left.map { it.name })
            }
            checkNotNull(RemovalPlan.make(core, Removing.Connection(connection.id))).run()
            assertTrue(core.connections().isEmpty())
        }
}
