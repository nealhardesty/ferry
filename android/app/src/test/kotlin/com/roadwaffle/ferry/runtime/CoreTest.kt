package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.ui.syncs.NewSyncModel
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.SyncStatus
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.ferry_ffi.Core
import uniffi.ferry_ffi.Event
import uniffi.ferry_ffi.EventListener
import uniffi.ferry_ffi.EventSubscription
import uniffi.ferry_ffi.SecretStore
import uniffi.ferry_ffi.Services
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** The app's own logic over the real core, with a folder in place of the phone's storage. */
@OptIn(ExperimentalCoroutinesApi::class)
class CoreTest {
    @get:Rule val temporary = TemporaryFolder()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val events = MutableSharedFlow<Event>(extraBufferCapacity = 4096)
    private lateinit var core: Core
    private lateinit var subscription: EventSubscription
    private lateinit var places: Places
    private lateinit var syncs: Syncs
    private lateinit var storage: FakeStorage
    private lateinit var folders: AppFolders

    private class FakeStorage(
        override val root: File,
    ) : DeviceStorage {
        var allowed = true
        override val name = "This Phone"

        override fun hiddenName(folder: String) = "$folder (Hidden from Other Apps)"

        override fun isAllowed() = allowed
    }

    private class MemorySecrets : SecretStore {
        private val held = mutableMapOf<String, String>()

        override suspend fun get(name: String) = held[name]

        override suspend fun set(
            name: String,
            value: String,
        ) {
            held[name] = value
        }

        override suspend fun delete(name: String) {
            held.remove(name)
        }
    }

    @Before
    fun start() =
        runBlocking {
            Dispatchers.setMain(Dispatchers.Default)
            val base = temporary.newFolder("app")
            folders =
                AppFolders(File(base, "d"), File(base, "s"), File(base, "c"), File(base, "t"), File(base, "k"))
            folders.make()
            storage = FakeStorage(temporary.newFolder("phone").canonicalFile)
            core = Core.start(folders.config(), Services(MemorySecrets(), emptyList()))
            core.setUtcOffsetMinutes(0)
            subscription =
                core.subscribe(
                    object : EventListener {
                        override fun onEvent(event: Event) {
                            events.tryEmit(event)
                        }
                    },
                )
            places = Places(core, events, scope, storage, folders)
            syncs = Syncs(core, events, scope, places)
            places.begin()
            syncs.begin()
        }

    @After
    fun stop() =
        runBlocking {
            core.stop()
            scope.cancel()
            Dispatchers.resetMain()
        }

    private suspend fun waitForStatus(
        id: Long,
        status: SyncStatus,
    ) = withTimeout(30.seconds) {
        syncs.state.first { state -> state.sync(id)?.let(state::status) == status }
    }

    private suspend fun newSync(
        first: SyncFolder,
        other: SyncFolder,
    ): Long {
        val model = NewSyncModel(core, places, first) { one, two -> "$one and $two" }
        model.setOther(other)
        val made = CompletableDeferred<Long>()
        model.start(made::complete)
        return withTimeout(30.seconds) {
            // Whichever comes first: the sync, or the reason there is none.
            while (!made.isCompleted) {
                model.state.value.problem
                    ?.let { error("New Sync failed: ${it.code}") }
                kotlinx.coroutines.delay(20)
            }
            made.await()
        }
    }

    @Test
    fun `the phone is one location, made once, and only when it is allowed`() =
        runBlocking {
            val phone = places.phone()
            assertEquals(phone.id, places.phone().id)
            assertEquals(listOf("This Phone"), core.locations().map { it.name })
            assertTrue(places.isWholePhone(phone))
            assertFalse(places.isHiddenFromOthers(phone))
        }

    @Test
    fun `three taps make a sync that copies, both ways, and says so`() =
        runBlocking {
            val photos = File(storage.root, "Photos").apply { mkdirs() }
            File(photos, "one.txt").writeText("one")
            val phone = places.phone()

            val id = newSync(SyncFolder.Existing(phone.id, "Photos"), SyncFolder.New(hidden = false))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)

            val copy = File(storage.root, "Ferry/Photos")
            assertEquals("one", File(copy, "one.txt").readText())
            assertEquals(
                "Photos",
                syncs.state.value
                    .sync(id)!!
                    .sync.settings.name,
            )

            File(copy, "two.txt").writeText("two")
            syncs.run(id)
            withTimeout(30.seconds) { while (!File(photos, "two.txt").exists()) kotlinx.coroutines.delay(20) }
            assertEquals("two", File(photos, "two.txt").readText())
        }

    @Test
    fun `a new folder is new, whatever an old one of that name still holds`() =
        runBlocking {
            File(storage.root, "Photos").mkdirs()
            File(storage.root, "Photos/one.txt").writeText("one")
            val old = File(storage.root, "Ferry/Photos").apply { mkdirs() }
            File(old, "left.txt").writeText("left behind")
            val phone = places.phone()

            val id = newSync(SyncFolder.Existing(phone.id, "Photos"), SyncFolder.New(hidden = false))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)

            assertEquals("one", File(storage.root, "Ferry/Photos 2/one.txt").readText())
            assertEquals(listOf("left.txt"), old.list()?.toList())
            assertFalse(File(storage.root, "Photos/left.txt").exists())
        }

    @Test
    fun `a hidden folder is Ferry's alone and is named after the sync`() =
        runBlocking {
            File(storage.root, "Notes").mkdirs()
            File(storage.root, "Notes/a.txt").writeText("a")
            val phone = places.phone()
            val id = newSync(SyncFolder.Existing(phone.id, "Notes"), SyncFolder.New(hidden = true))
            syncs.run(id)
            waitForStatus(id, SyncStatus.UpToDate)
            assertEquals("a", File(folders.hidden, "Notes/a.txt").readText())
            val hidden = core.locations().single { places.isHiddenFromOthers(it) }
            assertEquals("Notes (Hidden from Other Apps)", hidden.name)
        }
}
