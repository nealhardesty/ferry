package com.roadwaffle.ferry.ui

import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.ui.connections.ConnectionForm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.SmbSignIn

class ConnectionFormTest {
    private val smb = ConnectionForm(ConnectionKind.SMB, host = " nas.local ", user = "ferry", password = "p ")

    @Test
    fun `says what is missing, one thing at a time`() {
        assertEquals(R.string.form_missing_address, ConnectionForm(ConnectionKind.SMB).missing())
        assertEquals(R.string.form_missing_user, smb.copy(user = "").missing())
        assertNull(smb.copy(user = "", signIn = SmbSignIn.GUEST).missing())
        assertEquals(R.string.form_bad_port, smb.copy(port = "0").missing())
        assertEquals(R.string.form_bad_port, smb.copy(port = "70000").missing())
        assertEquals(R.string.form_missing_share, smb.copy(allShares = false).missing())
        assertNull(smb.missing())
    }

    @Test
    fun `an SMB draft is trimmed, but its password is not`() {
        val draft = smb.draft()
        val settings = (draft.settings as ConnectionSettings.Smb).smb
        assertEquals("nas.local", settings.host)
        assertEquals("", settings.share)
        assertEquals("p ", draft.secret)
        assertEquals("nas.local", draft.name)
        assertNull(smb.copy(signIn = SmbSignIn.GUEST).draft().secret)
    }

    @Test
    fun `a WebDAV address needs a server, and warns when it is not encrypted`() {
        val form = ConnectionForm(ConnectionKind.WEB_DAV, url = "http://cloud.example/dav", user = "me")
        assertNull(form.missing())
        assertTrue(form.isInTheOpen())
        assertFalse(form.copy(url = "https://cloud.example/dav").isInTheOpen())
        assertEquals(R.string.form_missing_address, form.copy(url = "cloud.example").missing())
        assertEquals("cloud.example", form.suggestedName())
    }
}
