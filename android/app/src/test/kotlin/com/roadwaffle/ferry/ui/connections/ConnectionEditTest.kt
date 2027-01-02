package com.roadwaffle.ferry.ui.connections

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionDraft
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.LocationDraft
import uniffi.ferry_ffi.S3Settings
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import uniffi.ferry_ffi.WebDavSettings
import kotlin.time.Duration.Companion.seconds

/** A connection that is there, changed in its form. Nothing here reaches a server. */
class ConnectionEditTest : CoreFixture() {
    private val smb = SmbSettings("nas.example", "nas.tail.example", 1445u, "Media", "ann", "HOME", SmbSignIn.ACCOUNT)

    private suspend fun added(settings: ConnectionSettings) =
        core.addConnection(ConnectionDraft("Shelf", settings, secret = "made-up", accountId = null))

    private suspend fun save(
        record: ConnectionRecord,
        change: (ConnectionForm) -> ConnectionForm,
    ): ConnectionRecord {
        val model = ConnectionFormModel(core, record.kind, record)
        model.change(change)
        val saved = CompletableDeferred<Unit>()
        model.save { saved.complete(Unit) }
        withTimeout(30.seconds) { saved.await() }
        return core.connection(record.id)
    }

    @Test
    fun `a form that is opened and saved changes nothing, for every kind`() =
        runBlocking {
            listOf(
                ConnectionSettings.Smb(smb),
                ConnectionSettings.Smb(smb.copy(share = "", awayHost = null, domain = null)),
                ConnectionSettings.WebDav(WebDavSettings("https://dav.example/files/", "ann", "ab".repeat(32))),
                ConnectionSettings.S3(S3Settings(null, "eu-west-1", "photos", "2026/raw", "KEY", false)),
                ConnectionSettings.S3(S3Settings("https://s3.example", null, "photos", null, "KEY", true)),
            ).forEach { settings ->
                val before = added(settings)
                val after = save(before) { it }
                assertEquals(before.settings, after.settings)
                assertEquals(before.name, after.name)
                assertTrue(after.hasSecret)
            }
        }

    @Test
    fun `an empty password keeps the stored one, and a guest has none`() =
        runBlocking {
            val before = added(ConnectionSettings.Smb(smb))
            assertEquals("", ConnectionForm.of(before).password)
            assertNull(ConnectionForm.of(before).draft().secret)
            assertEquals(
                "new",
                ConnectionForm
                    .of(before)
                    .copy(password = "new")
                    .draft()
                    .secret,
            )
            val moved = save(before) { it.copy(host = "other.example") }
            assertEquals(ConnectionSettings.Smb(smb.copy(host = "other.example")), moved.settings)
            assertTrue(moved.hasSecret)
            val guest = save(moved) { it.copy(signIn = SmbSignIn.GUEST) }
            assertFalse(guest.hasSecret)
        }

    @Test
    fun `the key of a bucket is asked for only when there is none`() =
        runBlocking {
            val s3 = ConnectionSettings.S3(S3Settings(null, null, "photos", null, "KEY", true))
            assertNull(ConnectionForm.of(added(s3)).missing())
            val without = core.addConnection(ConnectionDraft("Bare", s3, secret = null, accountId = null))
            assertEquals(R.string.form_missing_key, ConnectionForm.of(without).missing())
            assertEquals(
                R.string.form_missing_key,
                ConnectionForm(ConnectionKind.S3, bucket = "photos", user = "KEY").missing(),
            )
        }

    @Test
    fun `the shares cannot be chosen anew while a sync keeps its place by them`() =
        runBlocking {
            val all = added(ConnectionSettings.Smb(smb.copy(share = "")))

            suspend fun opened(): ConnectionFormState {
                val model = ConnectionFormModel(core, all.kind, all, oneShare = true)
                return withTimeout(30.seconds) { model.state.first { it.sharesKnown } }
            }
            assertTrue(opened().canChangeShares)
            assertFalse(opened().form.allShares)
            val location =
                core.addLocation(
                    LocationDraft("Shelf", all.id, "Media", bookmark = null, createFolder = false, probe = false),
                )
            places.reload()
            assertTrue(opened().canChangeShares)

            newSync(SyncFolder.Existing(location.id, ""), SyncFolder.New(hidden = true))
            val state = opened()
            assertEquals(SharesUse.SYNCS, state.sharesUse)
            assertFalse(state.canChangeShares)
            // It was opened to choose one share, and shows them as they are.
            assertTrue(state.form.allShares)
            assertNull(state.form.missing())
        }

    @Test
    fun `it can open with one share chosen, when the server does not list them`() =
        runBlocking {
            val all = added(ConnectionSettings.Smb(smb.copy(share = "")))
            assertTrue(ConnectionForm.of(all).allShares)
            val one = ConnectionForm.of(all, oneShare = true)
            assertFalse(one.allShares)
            assertTrue(one.needsShare)
        }

    @Test
    fun `a password is sent unencrypted only after a yes, for that server`() =
        runBlocking {
            val before = added(ConnectionSettings.WebDav(WebDavSettings("https://dav.example/", "ann", null)))
            val model = ConnectionFormModel(core, before.kind, before)
            model.change { it.copy(url = "http://dav.example/") }
            val saved = CompletableDeferred<Unit>()
            model.save { saved.complete(Unit) }
            val job = checkNotNull(model.state.value.inTheOpen)
            assertFalse(model.state.value.busy)
            model.keepPrivate()
            assertEquals(before.settings, core.connection(before.id).settings)
            model.sendInTheOpen(job)
            withTimeout(30.seconds) { saved.await() }
            val after = core.connection(before.id)
            assertEquals("http://dav.example/", (after.settings as ConnectionSettings.WebDav).webdav.url)
            // It was answered for this server when it was saved, and not for another one.
            val again = ConnectionFormModel(core, after.kind, after)
            again.change { it.copy(url = "http://dav.example/files") }
            again.test()
            assertNull(again.state.value.inTheOpen)
            again.stopTest()
            val other = ConnectionFormModel(core, after.kind, after)
            other.change { it.copy(url = "http://other.example/") }
            other.test()
            assertTrue(other.state.value.inTheOpen != null)
        }
}
