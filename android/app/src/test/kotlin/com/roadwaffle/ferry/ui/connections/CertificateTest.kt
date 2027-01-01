package com.roadwaffle.ferry.ui.connections

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.CoreFixture
import com.roadwaffle.ferry.runtime.OwnCertificateServer
import com.roadwaffle.ferry.ui.common.CertificateFacts
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.ConnectionState
import java.io.File
import kotlin.time.Duration.Companion.seconds

/** A server with a certificate of its own: asked about, trusted, and asked about again when it changes (SPEC §8.7). */
class CertificateTest : CoreFixture() {
    private val keys: File by lazy { temporary.newFolder("keys") }

    private fun model(address: String) =
        ConnectionFormModel(core, ConnectionKind.WEB_DAV).apply {
            change { it.copy(url = address, user = "ann", password = "made-up") }
        }

    private suspend fun ConnectionFormModel.until(check: (ConnectionFormState) -> Boolean) =
        withTimeout(30.seconds) { state.first { !it.busy && check(it) } }

    @Test
    fun `what was pressed goes on once the certificate is trusted, and nothing was sent before`() =
        runBlocking {
            OwnCertificateServer(keys, "shelf").use { server ->
                val model = model(server.address)
                val added = CompletableDeferred<Long>()
                model.add(added::complete)
                val asked = checkNotNull(model.until { it.certificate != null }.certificate)
                assertEquals("127.0.0.1", asked.host)
                assertNull(asked.before)
                assertEquals("shelf", CertificateFacts.of(asked.certificate.der).subject)
                assertTrue(CertificateFacts.of(asked.certificate.der).own)
                assertTrue(server.asked.isEmpty())
                model.answerCertificate(true)
                withTimeout(30.seconds) { added.await() }
                val kept = core.connections().single().settings as ConnectionSettings.WebDav
                assertEquals(asked.certificate.fingerprint, kept.webdav.pinnedCertificate)
            }
        }

    @Test
    fun `one that is not trusted adds nothing and sends nothing`() =
        runBlocking {
            OwnCertificateServer(keys, "shelf").use { server ->
                val model = model(server.address)
                model.add { error("it must not be added") }
                model.until { it.certificate != null }
                model.answerCertificate(false)
                assertEquals(R.string.certificate_refused, model.until { it.problem != null }.problem?.headline)
                assertTrue(server.asked.isEmpty() && core.connections().isEmpty())
            }
        }

    @Test
    fun `another certificate than the trusted one is shown beside it`() =
        runBlocking {
            val first = OwnCertificateServer(keys, "shelf")
            val model = model(first.address)
            val added = CompletableDeferred<Long>()
            model.add(added::complete)
            model.until { it.certificate != null }
            model.answerCertificate(true)
            withTimeout(30.seconds) { added.await() }
            val trusted = core.connections().single()
            first.close()
            OwnCertificateServer(keys, "renewed", first.port).use { second ->
                val report = core.testConnection(trusted.id).wait()
                assertEquals(UNTRUSTED, report.failure?.detail()?.code)
                assertTrue(second.asked.isEmpty())
                val dav = (trusted.settings as ConnectionSettings.WebDav).webdav
                val asked = checkNotNull(core.presented(dav.url, dav.pinnedCertificate))
                assertEquals(dav.pinnedCertificate, asked.before)
                assertNotEquals(asked.before, asked.certificate.fingerprint)
                core.trust(trusted, asked.certificate.fingerprint)
                assertTrue(core.testConnection(trusted.id).wait().ok)
                assertTrue(core.connection(trusted.id).hasSecret)
            }
        }

    @Test
    fun `a certificate is trusted for its own server only`() {
        val form = ConnectionForm(ConnectionKind.WEB_DAV, url = "https://nas.local:8443/dav").trusting("ab".repeat(32))
        assertEquals("ab".repeat(32), form.copy(url = "https://nas.local:8443/other").pinned)
        assertNull(form.copy(url = "https://nas.local:9443/dav").pinned)
        assertNull(form.copy(url = "https://elsewhere.example/dav").pinned)
    }

    @Test
    fun `a server that is away can be kept for later`() =
        runBlocking {
            val gone = OwnCertificateServer(keys, "shelf").apply { close() }
            val model = model(gone.address)
            model.test()
            val away = model.until { it.report != null }
            assertEquals(ConnectionState.UNREACHABLE, away.report?.state)
            assertTrue(away.canSaveForLater)
            val added = CompletableDeferred<Long>()
            model.saveForLater(added::complete)
            val location = withTimeout(30.seconds) { added.await() }
            assertEquals(location, core.locations().single { it.connectionId != null }.id)
            model.change { it.copy(url = "https://127.0.0.1:1/") }
            assertFalse(model.until { true }.canSaveForLater)
        }

    @Test
    fun `a fingerprint is read in lines of eight pairs`() {
        val shown = CertificateFacts.shown("0aff".repeat(16))
        val lines = CertificateFacts.lines(shown).lines()
        assertEquals(4, lines.size)
        assertEquals("0A:FF:0A:FF:0A:FF:0A:FF", lines.first())
        assertNull(CertificateFacts.of(byteArrayOf(1, 2, 3)).subject)
    }
}
