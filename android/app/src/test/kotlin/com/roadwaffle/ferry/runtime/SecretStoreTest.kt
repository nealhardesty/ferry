package com.roadwaffle.ferry.runtime

import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.ferry_ffi.FerryException
import javax.crypto.KeyGenerator

class SecretStoreTest {
    @get:Rule val folder = TemporaryFolder()

    private fun newKey() = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()

    private val key = newKey()
    private val store by lazy { KeystoreSecretStore(folder.root) { key } }

    @Test
    fun `keeps, replaces and forgets a secret`() =
        runTest {
            assertNull(store.get("connection.1.password"))
            store.set("connection.1.password", "first")
            store.set("connection.1.password", "pässwörd \uD83D\uDD11")
            assertEquals("pässwörd \uD83D\uDD11", store.get("connection.1.password"))
            store.delete("connection.1.password")
            store.delete("connection.1.password")
            assertNull(store.get("connection.1.password"))
        }

    @Test
    fun `the secret is in no file as it is`() =
        runTest {
            store.set("name", "a-secret-in-the-clear")
            folder.root.walk().filter { it.isFile }.forEach {
                assertFalse(it.readBytes().decodeToString().contains("a-secret"))
            }
        }

    @Test
    fun `another key, a swapped file and a damaged file are refused, not misread`() =
        runTest {
            store.set("one", "1")
            store.set("two", "2")
            val (one, two) = folder.root.listFiles()!!.sorted()
            one.copyTo(two, overwrite = true)
            val names = listOf("one", "two").count { runCatching { store.get(it) }.isFailure }
            assertEquals(1, names)

            one.writeBytes(byteArrayOf(1, 2, 3))
            two.writeBytes(byteArrayOf(1, 2, 3))
            assertThrows(FerryException.Auth::class.java) { kotlinx.coroutines.runBlocking { store.get("one") } }

            store.set("one", "1")
            val stranger = newKey()
            val other = KeystoreSecretStore(folder.root) { stranger }
            assertThrows(FerryException.Auth::class.java) { kotlinx.coroutines.runBlocking { other.get("one") } }
        }
}
