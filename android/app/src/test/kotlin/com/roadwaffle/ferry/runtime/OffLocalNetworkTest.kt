package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest

/** Leave for the local network is asked for where it is used, and nowhere else. */
class OffLocalNetworkTest : CoreFixture() {
    private suspend fun folder(): Long {
        val path = temporary.newFolder("Shelf").canonicalPath
        return core.addLocation(LocationDraft("Shelf", null, path, null, createFolder = false, probe = true)).id
    }

    private suspend fun vault(
        on: Long,
        name: String,
    ): Long {
        val request = VaultCreateRequest(on, name, "a made-up one", VaultCipher.AES_GCM, false, false, null)
        val made = core.createVault(request).vault
        core.unlockVault(made.id, "a made-up one", skipUnreadable = false)
        return checkNotNull(made.locationId)
    }

    private suspend fun places() =
        PlacesState(
            all = core.locations(),
            connections = core.connections().associateBy { it.id },
            vaults = core.vaults(),
        )

    @Test
    fun `a vault on this phone needs no network, nor a folder or a vault in it`() =
        runBlocking {
            val shelf = folder()
            val safe = vault(shelf, "Safe")
            val folder = core.addSyncFolder(safe, "Papers", createFolder = true).id
            val deep = vault(core.addSyncFolder(safe, "Deep", createFolder = true).id, "Deep")
            assertTrue(places().areOffLocalNetwork(listOf(shelf, safe, folder, deep)))
        }

    @Test
    fun `a server needs it, and so does a place nobody knows`() =
        runBlocking {
            val smb = SmbSettings("nas.example", null, 445u, "", "ann", null, SmbSignIn.ACCOUNT)
            val nas = core.addConnection(ConnectionDraft("NAS", ConnectionSettings.Smb(smb), "made-up", null))
            val media = core.addLocation(LocationDraft("M", nas.id, "M", null, createFolder = false, probe = false)).id
            assertFalse(places().areOffLocalNetwork(listOf(folder(), media)))
            assertFalse(places().areOffLocalNetwork(listOf(-1)))
        }
}
