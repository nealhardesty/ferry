package com.roadwaffle.ferry.runtime

import com.roadwaffle.ferry.runtime.GoogleClientId.Read
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GoogleClientIdTest {
    // Not of the exact shape Google issues, so `make secrets-check` can tell it from a real one.
    private val whole = "123456789012-made_up_for_tests.apps.googleusercontent.com"

    private fun found(text: String) = (GoogleClientId.read(text) as? Read.Found)?.id?.value

    @Test
    fun `an ID is found in whatever comes with it`() {
        assertEquals(whole, found(whole))
        assertEquals(whole, found("  Client ID\n${whole.uppercase()} \n"))
        assertEquals(whole, found("""{"installed":{"client_id":"$whole","project_id":"x"}}"""))
        assertNull(found("nothing.apps.googleusercontent.com"))
        assertEquals(Read.Nothing, GoogleClientId.read(""))
    }

    @Test
    fun `what is known to be for something else is not taken`() {
        assertEquals(Read.ForIPhone, GoogleClientId.read("com.googleusercontent.apps.123456789012-made_up_for_tests"))
        val plist = "<?xml version=\"1.0\"?><plist><dict><key>CLIENT_ID</key><string>$whole</string>"
        assertEquals(Read.ForIPhone, GoogleClientId.read("$plist<key>BUNDLE_ID</key>"))
        val secret = """{"installed":{"client_id":"$whole","client_secret":"made-up"}}"""
        assertEquals(Read.OtherKind, GoogleClientId.read(secret))
        assertEquals(Read.OtherKind, GoogleClientId.read("""{"web":{"client_id":"$whole"}}"""))
    }

    @Test
    fun `a shared note that mentions one is a file like any other`() {
        assertTrue(GoogleClientId.isClientFile(" $whole\n"))
        assertTrue(GoogleClientId.isClientFile("""{"installed":{"client_id":"$whole"}}"""))
        assertFalse(GoogleClientId.isClientFile("My client is $whole"))
        assertFalse(GoogleClientId.isClientFile("""{"a":1}"""))
        assertFalse(GoogleClientId.isClientFile(""))
    }

    @Test
    fun `it is shown masked and never printed`() {
        val id = GoogleClientId.find(whole)!!
        assertEquals("123456789012-made…ests.apps.googleusercontent.com", id.masked)
        assertFalse("123456789012" in "$id ${Read.Found(id)}")
    }

    @Test
    fun `the fingerprint is written as Google's page takes it`() {
        val signature = AppSignature.of("com.roadwaffle.ferry", "abc".toByteArray())
        assertEquals("A9:99:3E:36:47:06:81:6A:BA:3E:25:71:78:50:C2:6C:9C:D0:D8:9D", signature.sha1)
        assertFalse(signature.isRelease)
    }
}
