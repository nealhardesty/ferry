package com.roadwaffle.ferry.runtime

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.SmbSettings
import uniffi.ferry_ffi.SmbSignIn
import uniffi.ferry_ffi.WebDavSettings

class TailnetTest {
    @Test
    fun `a server of a tailnet is known by its address or its name`() {
        val inside =
            listOf(
                "100.64.0.1",
                "100.127.255.254:445",
                "nas.tail1234.ts.net",
                "NAS.tail1234.TS.NET.",
                "https://ann@nas.tail1234.ts.net:8443/dav",
                "fd7a:115c:a1e0::1",
                "[fd7a:115c:a1e0:ab12::1]:445",
            )
        val outside =
            listOf("100.63.0.1", "100.128.0.1", "192.168.1.4", "nas.local", "ts.net.example", "fd00::1", "", "1:2:x")
        inside.forEach { assertTrue(it, Tailnet.isHost(it)) }
        outside.forEach { assertFalse(it, Tailnet.isHost(it)) }
    }

    @Test
    fun `a connection needs it always, when away, or never`() {
        fun smb(
            host: String,
            away: String?,
        ) = TailnetUse.of(
            ConnectionSettings.Smb(SmbSettings(host, away, 445u, "", null, null, SmbSignIn.GUEST)),
        )
        assertEquals(TailnetUse.NONE, smb("nas.local", null))
        assertEquals(TailnetUse.AWAY, smb("nas.local", "nas.tail1234.ts.net"))
        assertEquals(TailnetUse.ONLY, smb("100.100.1.2", null))
        val dav = ConnectionSettings.WebDav(WebDavSettings("http://100.100.1.2:8080/dav", null, null))
        assertEquals(TailnetUse.ONLY, TailnetUse.of(dav))
    }
}
