package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.drive.driveOf
import com.roadwaffle.ferry.ui.drive.isDrivePage
import com.roadwaffle.ferry.ui.drive.withContent
import com.roadwaffle.ferry.ui.syncs.SyncFolder
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.ferry_ffi.AccountState
import uniffi.ferry_ffi.BrowseMode
import uniffi.ferry_ffi.BrowseRequest
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ItemKind
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** Signing in to Drive over the real core, with a stand-in for Google (SPEC §8.5). */
class DriveSignInsTest : CoreFixture() {
    private val client = "123456789012-made_up_for_tests.apps.googleusercontent.com"
    private lateinit var google: DriveStandIn
    private lateinit var secrets: MemorySecrets
    private lateinit var drive: DriveSignIns

    @Before
    fun standIn() {
        google = DriveStandIn()
        File(folders.support, "drive-stand-in").writeText(google.address)
        secrets = MemorySecrets()
        drive = again()
    }

    @After
    fun close() = google.close()

    /** As after Android ended Ferry: nothing is remembered but what the core kept. */
    private fun again() = DriveSignIns(core, secrets, scope, "com.example.ferry")

    private fun state(page: String) = page.substringAfter("state=").substringBefore('&')

    private fun answer(
        page: String,
        with: String = "code=made-up",
    ) = "com.example.ferry:/oauth2redirect?state=${state(page)}&$with"

    private suspend fun ended(of: DriveSignIns = drive) =
        withTimeout(30.seconds) {
            of.state.first { !it.busy && (it.problem != null || it.stage == DriveStage.CONNECTED) }
        }

    private fun kept() = coreSecrets.names + secrets.names

    private fun exchanges() = google.asked.count { it.startsWith("POST /token") }

    @Test
    fun `an ID becomes a Drive that was listed`() =
        runBlocking {
            drive.keep(GoogleClientId.find(client))
            assertEquals(client, drive.kept()?.value)
            val page = drive.start(client)!!
            assertTrue(page.startsWith("${google.address}/o/oauth2/v2/auth?"))
            assertTrue("redirect_uri=com.example.ferry%3A%2Foauth2redirect" in page)
            assertTrue("code_challenge_method=S256" in page && "secret" !in page)
            assertTrue(drive.receive(answer(page)))
            val end = ended()
            assertNull(end.problem?.code, end.problem)
            assertEquals(1, end.items)
            // The core has the ID with the account now.
            assertNull(drive.kept())

            places.reload()
            val location = end.location!!
            assertEquals(
                ConnectionKind.GOOGLE_DRIVE,
                places.state.value
                    .driveOf(location)
                    ?.kind,
            )
            assertEquals("Google Drive", places.state.value.name(location))
            // Nothing in Drive is on the local network, and a sync with it must not ask for that.
            assertTrue(places.state.value.areOffLocalNetwork(listOf(location)))
            assertFalse(places.state.value.areOffLocalNetwork(listOf(location, -1)))
            val listed =
                core.browse(BrowseRequest(location, "", null, null, BrowseMode.CACHE_ONLY, 0u, 10u)).items.single()
            assertTrue(isDrivePage(places.state.value, listed))
            assertEquals("doc-1", listed.storeId)
            // Not to be copied, moved or shared; the same on another store is left as it is.
            val file = listed.copy(name = "a.txt", path = "a.txt", kind = ItemKind.FILE)
            assertEquals(listOf(file), places.state.value.withContent(listOf(listed, file)))
            assertTrue(
                places.state.value
                    .withContent(listOf(listed.copy(kind = ItemKind.LINK)))
                    .isEmpty(),
            )
            val elsewhere = listed.copy(locationId = places.phone().id)
            assertEquals(listOf(elsewhere), places.state.value.withContent(listOf(elsewhere)))

            // Out, and gone.
            val account = drive.accounts().single()
            assertEquals(AccountState.OK, account.state)
            drive.disconnect(drive.connection(account)!!)
            assertTrue(drive.accounts().isEmpty() && core.connections().isEmpty())
            assertTrue(google.asked.any { it.startsWith("POST /revoke") })
        }

    @Test
    fun `a removal is finished when the screen that asked for it is closed`() =
        runBlocking {
            val page = drive.start(client)!!
            assertTrue(drive.receive(answer(page)))
            assertEquals(DriveStage.CONNECTED, ended().stage)
            val connection = drive.connection(drive.accounts().single())!!
            val screen = launch(start = CoroutineStart.UNDISPATCHED) { drive.disconnect(connection) }
            screen.cancelAndJoin()
            assertTrue(core.connections().isEmpty())
            assertTrue(drive.accounts().isEmpty())
            assertTrue("the sign-in and the client ID", kept().none { it.startsWith("account.") })
        }

    @Test
    fun `a stray or forged answer does nothing`() =
        runBlocking {
            assertFalse(drive.receive("com.example.ferry:/oauth2redirect?code=x&state=y"))
            val page = drive.start(client)!!
            assertFalse(drive.receive("com.example.ferry:/oauth2redirect?code=x&state=forged"))
            assertFalse(drive.receive("com.example.ferry:/oauth2redirect?code=x"))
            assertFalse(drive.receive("com.example.ferry:/elsewhere?code=x&state=${state(page)}"))
            assertFalse(drive.receive("not an address"))
            assertEquals(DriveStage.WAITING, drive.state.value.stage)
            assertEquals(0, exchanges())
            // The one under way is still good, and good once.
            assertTrue(drive.receive(answer(page)))
            ended()
            assertFalse(drive.receive(answer(page)))
            assertEquals(1, drive.accounts().size)
        }

    @Test
    fun `an answer is taken after Ferry was ended behind the browser`() =
        runBlocking {
            val page = drive.start(client)!!
            val next = again()
            assertFalse(next.receive("com.example.ferry:/oauth2redirect?code=x&state=forged"))
            assertTrue(next.receive(answer(page)))
            assertTrue(next.answered.value)
            assertNotNull(ended(next).location)
        }

    @Test
    fun `leaving the screen ends the sign-in`() =
        runBlocking {
            val page = drive.start(client)!!
            drive.cancel()
            withTimeout(30.seconds) { while (core.resumeDriveSignIn() != null) kotlinx.coroutines.delay(10) }
            assertFalse(drive.receive(answer(page)))
            assertFalse(again().receive(answer(page)))
            assertEquals(0, exchanges())
        }

    @Test
    fun `coming back with no answer is no failure, and a late answer still counts`() =
        runBlocking {
            val page = drive.start(client)!!
            drive.cameBack()
            assertTrue(drive.state.value.closed)
            assertNull(drive.state.value.problem)
            assertTrue(drive.receive(answer(page)))
            assertEquals(DriveStage.CONNECTED, ended().stage)
        }

    @Test
    fun `what Google refuses for is told apart`() =
        runBlocking {
            assertTrue(drive.receive(answer(drive.start(client)!!, "error=access_denied")))
            assertEquals(R.string.drive_declined, ended().problem?.headline)

            assertTrue(drive.receive(answer(drive.start(client)!!, "error=admin_policy_enforced")))
            assertEquals(DriveFault.POLICY, ended().fault)

            google.token = 401 to """{"error":"invalid_client","error_description":"The OAuth client was not found."}"""
            assertTrue(drive.receive(answer(drive.start(client)!!)))
            assertEquals(DriveFault.UNKNOWN_CLIENT, ended().fault)
            assertTrue(drive.accounts().isEmpty())

            // Drive left unticked on Google's page: signed in, and good for nothing.
            google.token = 200 to
                """{"access_token":"a","expires_in":3600,"refresh_token":"r","scope":"openid","token_type":"Bearer"}"""
            assertTrue(drive.receive(answer(drive.start(client)!!)))
            assertEquals(DriveFault.NOT_GRANTED, ended().fault)
            assertTrue(drive.accounts().isEmpty())

            google.token = null
            google.files =
                403 to """{"error":{"code":403,"message":"Drive API has not been used in project 1 before",
                    "errors":[{"reason":"accessNotConfigured"}]}}"""
            assertTrue(drive.receive(answer(drive.start(client)!!)))
            assertEquals(DriveFault.API_OFF, ended().fault)

            assertNull(drive.start("not an ID"))
            assertEquals(
                R.string.drive_bad_id,
                drive.state.value.problem
                    ?.headline,
            )
        }

    @Test
    fun `nothing of a sign-in is kept once its Drive is removed, from its own screen or from Settings`() =
        runBlocking {
            listOf(drive::disconnect, drive::remove).forEach { removes ->
                val before = kept()
                drive.keep(GoogleClientId.find(client))
                drive.receive(answer(drive.start(client)!!))
                ended()
                assertTrue(kept().size > before.size)
                removes(drive.connection(drive.accounts().single())!!)
                assertEquals(before, kept())
                assertTrue(drive.accounts().isEmpty() && core.connections().isEmpty() && drive.kept() == null)
            }
        }

    @Test
    fun `a Drive that a sync uses is not removed, not even in part`() =
        runBlocking {
            drive.receive(answer(drive.start(client)!!))
            val location = ended().location!!
            places.reload()
            newSync(SyncFolder.Existing(location, ""), SyncFolder.New(hidden = true))
            val connection = drive.connection(drive.accounts().single())!!
            val refused = runCatching { drive.disconnect(connection) }.exceptionOrNull()
            assertEquals(R.string.error_in_use, refused?.problem()?.headline)
            assertTrue(core.locations().any { it.id == location })
            assertEquals(AccountState.OK, drive.accounts().single().state)
        }

    @Test
    fun `signing in again keeps the location`() =
        runBlocking {
            drive.receive(answer(drive.start(client)!!))
            val location = ended().location
            val account = core.driveSignOut(drive.accounts().single().id)
            assertEquals(AccountState.NEEDS_SIGN_IN, account.state)
            // With the client the account has.
            val page = drive.start("", account.id)!!
            assertTrue("123456789012" in page)
            assertTrue(drive.receive(answer(page)))
            withTimeout(30.seconds) { drive.state.first { !it.busy } }
            assertNull(drive.state.value.problem)
            assertEquals(AccountState.OK, drive.accounts().single().state)
            assertEquals(listOf(location), core.locations().filter { it.connectionId != null }.map { it.id })
        }
}
