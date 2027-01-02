package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.syncs.NewSyncModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultCreateRequest
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** SD cards and USB drives as locations (SPEC §20.2), with folders in their place. */
class CardsTest : CoreFixture() {
    private val slot: File by lazy { temporary.newFolder("storage").canonicalFile }

    private fun card(
        id: String,
        name: String = "SD card",
    ) = Volume(id, name, File(slot, id).apply { mkdirs() }, writable = true)

    private suspend fun putIn(vararg cards: Volume) {
        storage.slot = slot
        storage.cards = cards.toList()
        places.returned()
    }

    private val PlacesState.names get() = listed.map { it.name }

    @Test
    fun `a card adds itself, goes with its card, and comes back as it was`() =
        runBlocking {
            val first = card("AAAA-0001")
            putIn(first)
            val made =
                places.state.value.listed
                    .single { it.path == first.root.path }
            core.renameLocation(made.id, "Camera")
            putIn()
            places.state.value.let {
                assertEquals(listOf("This Phone"), it.names)
                assertTrue(made.id in it.away && it.known.any { place -> place.id == made.id })
            }
            putIn(first)
            assertTrue("Camera" in places.state.value.names)
            assertEquals(
                made.id,
                places.state.value.listed
                    .single { it.name == "Camera" }
                    .id,
            )
        }

    @Test
    fun `a card that goes is away as soon as Android says so, and there again when it is back`() =
        runBlocking {
            val card = card("AAAA-0001")
            putIn(card)
            storage.changed.subscriptionCount.first { it > 0 }
            storage.cards = emptyList()
            storage.changed.emit(Unit)
            withTimeout(30.seconds) { places.state.first { it.away.size == 1 } }
            storage.cards = listOf(card)
            storage.changed.emit(Unit)
            withTimeout(30.seconds) { places.state.first { it.away.isEmpty() } }
            assertEquals(2, places.state.value.listed.size)
        }

    @Test
    fun `another card in the same slot is another location, whatever its name`() =
        runBlocking {
            putIn(card("AAAA-0001"))
            val first =
                places.state.value.listed
                    .single { it.name != "This Phone" }
            putIn(card("BBBB-0002"))
            val second =
                places.state.value.listed
                    .single { it.name != "This Phone" }
            assertNotEquals(first.id, second.id)
            assertEquals("SD card 2", second.name)
            assertTrue(first.id in places.state.value.away)
        }

    @Test
    fun `what was taken out of Ferry stays out until it is added again`() =
        runBlocking {
            val card = card("AAAA-0001")
            putIn(card)
            val ids =
                places.state.value.listed
                    .map { it.id }
            places.leave(ids)
            ids.forEach { core.removeLocation(it) }
            places.returned()
            assertTrue(
                places.state.value.known
                    .isEmpty(),
            )
            places.card(card)
            places.phone()
            assertEquals(
                setOf("This Phone", "SD card"),
                places.state.value.names
                    .toSet(),
            )
            places.returned()
            assertEquals(2, places.state.value.known.size)
        }

    @Test
    fun `nothing on a card is synced, nor what is in a vault kept there`() =
        runBlocking {
            val card = card("AAAA-0001")
            putIn(card)
            val location =
                places.state.value.listed
                    .single { it.path == card.root.path }
            File(card.root, "Photos").mkdir()
            val folder = core.addSyncFolder(location.id, "Safe", createFolder = true)
            val vault =
                core.createVault(
                    VaultCreateRequest(folder.id, "Safe", "made-up-words", VaultCipher.AES_GCM, false, false, null),
                )
            places.reload()
            val now = places.state.value
            val inside = checkNotNull(vault.vault.locationId)
            assertTrue(listOf(location.id, folder.id, inside).all(now::isOnCard))
            assertFalse(now.isOnCard(places.phone().id))
            assertEquals(
                QuickOffer.OnCard,
                QuickSync.offer(syncs.state.value, now, location.id, "Photos", null, null),
            )
            val model =
                NewSyncModel(core, places, SyncFolder.Existing(location.id, "Photos")) { one, two -> "$one and $two" }
            model.setOther(SyncFolder.New(hidden = false))
            model.start({ error("it must not start") })
            val said = withTimeout(30.seconds) { model.state.first { it.problem != null } }
            assertEquals(R.string.card_no_sync, said.problem?.headline)
            assertTrue(core.syncs().isEmpty())
            putIn()
            assertTrue(
                places.state.value.away
                    .containsAll(listOf(location.id, folder.id, inside)),
            )
        }

    @Test
    fun `the ID of a card is read from its path alone`() {
        assertEquals("8019-1209", VolumePath.idOf("/storage/8019-1209"))
        assertEquals("8019-1209", VolumePath.idOf("/storage/8019-1209/DCIM/a.jpg"))
        assertEquals("5E3A-12", VolumePath.idOf("/mnt/media_rw/5E3A-12"))
        assertNull(VolumePath.idOf("/storage/emulated/0/DCIM"))
        assertNull(VolumePath.idOf("/data/user/0/files"))
        assertTrue(VolumePath.isUsb("/mnt/media_rw/5E3A-12/x"))
        assertFalse(VolumePath.isUsb("/storage/8019-1209"))
    }
}
